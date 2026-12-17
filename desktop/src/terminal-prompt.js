// Codex's inline composer accepts SGR mouse drags but has no select-all key.
// Anchor at the prompt prefix and let Codex clamp the drag to the draft's end.
export function codexPromptSelection(terminal) {
  const { buffer: { active }, cols, rows, modes } = terminal;
  if (active.type !== "alternate" || !["drag", "any"].includes(modes.mouseTrackingMode)) return;
  const { baseY, cursorX, cursorY } = active;
  if (cursorY >= rows - 2) return;
  const cell = active.getNullCell();
  for (let row = cursorY; row >= 0; row--) {
    const line = active.getLine(baseY + row);
    const prefix = line?.translateToString(true).search(/\S/) ?? -1;
    if (prefix < 0 || prefix + 2 > cursorX) continue;
    const mark = line.getCell(prefix, cell);
    if (mark?.getChars() === "›" && mark.isBold() && !line.getCell(prefix + 1, cell)?.getChars().trim()) {
      // Codex paints dim scroll arrows in the composer's reserved right margin.
      for (let y = row; y < rows; y++) {
        const edge = active.getLine(baseY + y)?.getCell(cols - 1, cell);
        if (edge?.isDim() && /^[↑↓]$/.test(edge.getChars())) return;
      }
      return `\x1b[<0;${prefix + 3};${row + 1}M\x1b[<32;${cols};${rows}M`;
    }
  }
}

export function bindCodexPromptSelection(terminal, canSelect) {
  let sgrMouse = false;
  let cursorVisible = true;
  let nextRender, timeout;
  const { textarea } = terminal;
  const modes = ["h", "l"].map(final => terminal.parser.registerCsiHandler({ prefix: "?", final }, params => {
    if (params.includes(1006)) sgrMouse = final === "h";
    if (params.includes(25)) cursorVisible = final === "h";
    return false;
  }));
  function cancel() {
    nextRender?.dispose();
    nextRender = undefined;
    clearTimeout(timeout);
  }
  function select() {
    cancel();
    if (textarea.ownerDocument.activeElement !== textarea || !canSelect() || !sgrMouse || !cursorVisible) return;
    const selection = codexPromptSelection(terminal);
    // Mouse-up would invoke Codex's copy-on-select and replace the clipboard.
    if (selection) terminal.input(selection, false);
  }
  for (const type of ["keydown", "paste", "blur"]) textarea.addEventListener(type, cancel, true);
  return {
    selectAll(flushedComposition) {
      terminal.clearSelection();
      cancel();
      if (!canSelect()) return;
      if (flushedComposition) {
        nextRender = terminal.onWriteParsed(select);
        timeout = setTimeout(cancel, 250);
      } else select();
    },
    dispose() {
      cancel();
      for (const mode of modes) mode.dispose();
      for (const type of ["keydown", "paste", "blur"]) textarea.removeEventListener(type, cancel, true);
    },
  };
}
