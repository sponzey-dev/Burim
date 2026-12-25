// Codex's inline composer accepts SGR mouse drags but has no select-all key.
// Anchor at the prompt prefix and let Codex clamp the drag to the draft's end.
export function codexPromptSelection(terminal) {
  const { buffer: { active }, cols, rows, modes } = terminal;
  if (active.type !== "alternate" || !["drag", "any"].includes(modes.mouseTrackingMode)) return;
  const { baseY, cursorX, cursorY } = active;
  // Narrow split panes can hide the footer, leaving only one blank row.
  if (cursorY >= rows - 1 || (cursorY === rows - 2 &&
      active.getLine(baseY + rows - 1)?.translateToString(true).trim())) return;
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
    canEdit: () => sgrMouse && cursorVisible && canSelect(),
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
  return promptSelection(terminal)?.text;
}

function promptSelection(terminal, cutting = false) {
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
  let text = "", touches = false, lastRow = -1, lastColumn, first;
  const end = Math.max(rows - 2, cursorY + 1);
  for (let y = top; y < end; y++) {
    const line = active.getLine(baseY+y);
    if (!line || (y > top && line.translateToString(true,0,start).trim())) break;
    // A paste or attachment chip stands in for a larger payload. Cutting
    // its screen label would lose the actual content.
    if (cutting && /\[(?:Pasted Content\b|Image #\d+)/i.test(line.translateToString(true))) return;
    for (let x = start; x < cols; x++) {
      const glyph = line.getCell(x,cell);
      if (!glyph?.getWidth() || !glyph.isInverse() || !glyph.getChars()) continue;
      first ??= [y,x];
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
  if (touches && text) return {text, position:[top,...first,lastRow,lastColumn,cursorX,cursorY].join(",")};
}

// Codex owns its selection. A single Backspace replaces that selection.
// Never turn a terminal scrollback selection into a destructive PTY input.
export function bindTerminalCut(terminal, currentSession, write, report) {
  const {element,textarea} = terminal;
  const doc = textarea.ownerDocument;
  let revision = 0, busy = false, disposed = false, deleted;
  const invalidate = () => { revision++; };
  function selected() {
    if (disposed || doc.activeElement !== textarea || !doc.hasFocus() || terminal.hasSelection()) return;
    const session = currentSession();
    if (!session) return;
    const range = promptSelection(terminal,true);
    if (range) return {...range,session};
  }
  const same = (a,b) => a && b && a.session === b.session && a.position === b.position && a.text === b.text;
  async function cut(event) {
    const range = selected();
    if (!range) return;
    event?.preventDefault();
    event?.stopImmediatePropagation();
    if (busy || event?.repeat || same(range,deleted)) return;
    const start = revision;
    busy = true;
    try {
      await write(range.text);
      if (start !== revision || !same(range,selected())) return;
      deleted = range;
      terminal.input("\x7f",true);
    } catch (error) {
      if (!disposed && currentSession() === range.session) report(error);
    } finally {
      busy = false;
    }
  }
  const key = event => {
    if (event.metaKey && !event.altKey && !event.ctrlKey && !event.shiftKey &&
        !event.isComposing && event.keyCode !== 229 &&
        (event.code ? event.code === "KeyX" : event.key?.toLowerCase() === "x")) {
      void cut(event);
    }
  };
  const before = event => { if (selected()) event.preventDefault(); };
  const listeners = [
    [element,"keydown",key], [element,"pointerdown",invalidate],
    [textarea,"beforecut",before], [textarea,"cut",cut],
    ...["blur","compositionstart","input","paste"].map(type => [textarea,type,invalidate]),
  ];
  const subscriptions = [
    terminal.onData(invalidate), terminal.onResize(invalidate), terminal.onSelectionChange(invalidate),
    terminal.onWriteParsed(() => {
      if (deleted && !same(deleted,selected())) deleted = undefined;
    }),
  ];
  for (const [target,type,fn] of listeners) target.addEventListener(type,fn,true);
  const dispose = () => {
    disposed = true;
    invalidate();
    for (const sub of subscriptions) sub.dispose();
    for (const [target,type,fn] of listeners) target.removeEventListener(type,fn,true);
  };
  dispose.prepare = () => {
    const range = selected();
    if (!range || busy || same(range, deleted)) return;
    return () => same(range, selected()) && cut();
  };
  return dispose;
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
  const dispose = () => {
    textarea.removeEventListener("beforecopy",before,true);
    textarea.removeEventListener("copy",copy,true);
    terminal.element.removeEventListener("keydown",key,true);
  };
  dispose.prepare = () => {
    const text = selection();
    if (text) return () => selection() === text && write(text);
  };
  return dispose;
}
