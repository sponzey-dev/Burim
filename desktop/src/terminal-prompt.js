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

// Codex paints its own selection (SGR 7) when it owns mouse reporting.
// Read only the contiguous highlighted run touching the live composer cursor.
export function promptCopyText(terminal) {
  const {buffer:{active}, cols, rows} = terminal;
  if (!codexPromptSelection(terminal)) return;
  const {baseY, cursorX, cursorY} = active;
  const cell = active.getNullCell();
  let top = cursorY, start;
  for (; top >= 0; top--) {
    const line = active.getLine(baseY+top);
    const prefix = line?.translateToString(true).search(/\S/) ?? -1;
    if (prefix >= 0 && line.getCell(prefix,cell)?.getChars() === "›" && cell.isBold()) {
      start = prefix + 2;
      break;
    }
  }
  if (start == null) return;
  let text = "", touches = false, lastRow = -1, lastColumn;
  for (let y = top; y < rows-2; y++) {
    const line = active.getLine(baseY+y);
    if (!line || (y > top && line.translateToString(true,0,start).trim())) break;
    for (let x = start; x < cols; x++) {
      const glyph = line.getCell(x,cell);
      if (!glyph?.getWidth() || !glyph.isInverse() || !glyph.getChars()) continue;
      if (lastRow !== -1 && (y === lastRow ? lastColumn !== x : x !== start)) return;
      if (y === cursorY && (x === cursorX || x+glyph.getWidth() === cursorX)) touches = true;
      if (lastRow !== -1 && y !== lastRow) {
        // Codex reserves the final column. A two-cell glyph can wrap one
        // column earlier, leaving a single unselected space on the right.
        const wraps = lastColumn + glyph.getWidth() > cols - 1;
        text += "\n".repeat(y - lastRow - Number(wraps));
      }
      text += glyph.getChars();
      lastRow = y;
      lastColumn = x+glyph.getWidth();
    }
  }
  if (touches && text) return text;
}

export function bindTerminalCopy(terminal, selected, canCopyPrompt, write) {
  const {textarea} = terminal;
  const selection = () => {
    if (!selected() || textarea.ownerDocument.activeElement !== textarea) return;
    if (terminal.hasSelection()) return terminal.getSelection();
    if (canCopyPrompt()) return promptCopyText(terminal);
  };
  const before = event => { if (selection()) event.preventDefault(); };
  const copy = event => {
    const text = selection();
    if (!text || !event.clipboardData) return;
    event.clipboardData.setData("text/plain",text);
    event.preventDefault();
    event.stopImmediatePropagation();
  };
  const key = event => {
    if (!event.metaKey || event.altKey || event.ctrlKey || event.shiftKey ||
        (event.code ? event.code !== "KeyC" : event.key?.toLowerCase() !== "c")) return;
    const text = selection();
    if (!text) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    if (!event.repeat) write(text);
  };
  textarea.addEventListener("beforecopy",before,true);
  textarea.addEventListener("copy",copy,true);
  terminal.element.addEventListener("keydown",key,true);
  return () => {
    textarea.removeEventListener("beforecopy",before,true);
    textarea.removeEventListener("copy",copy,true);
    terminal.element.removeEventListener("keydown",key,true);
  };
}
