import { findMatches } from "./editor-find.js";
import { bindMessage } from "./i18n.js";

export function findTerminalMatches(buffer, cols, query) {
  if (!query) return [];
  const results = [];
  const cell = buffer.getNullCell();
  let text = "";
  let rows = [];
  let line = buffer.getLine(0);

  for (let row = 0; line && row < buffer.length; row++) {
    const next = buffer.getLine(row + 1);
    const wraps = Boolean(next?.isWrapped);
    let end = Math.min(cols, line.length);
    // xterm leaves an empty margin cell when a wide glyph must wrap.
    if (wraps && end && next.getCell(0, cell)?.getWidth() === 2 &&
        line.getCell(end - 1, cell)?.getWidth() === 1 && !cell.getChars()) end--;
    const part = line.translateToString(!wraps, 0, end);
    rows.push({ row, line, end, offset: text.length });
    text += part;
    line = next;
    if (wraps) continue;

    const matches = findMatches(text, query);
    if (matches.length) {
      // Each UTF-16 unit of a combined glyph maps back to the same cell.
      const positions = [];
      for (const segment of rows) {
        let offset = segment.offset;
        for (let column = 0; column < segment.end && offset < text.length; column++) {
          const glyph = segment.line.getCell(column, cell);
          const width = glyph.getWidth();
          if (!width) continue;
          const position = { row: segment.row, column, width };
          const units = glyph.getChars().length || 1;
          for (let unit = 0; unit < units; unit++) positions[offset++] = position;
        }
      }
      for (const { start, end } of matches) {
        const { row, column } = positions[start];
        const last = positions[end - 1];
        results.push({
          row, column, endRow: last.row, endColumn: last.column + last.width,
          length: (last.row - row) * cols + last.column + last.width - column,
          firstRow: rows[0].row, offset: start,
        });
      }
    }
    rows = [];
    text = "";
  }
  return results;
}

export function bindTerminalFind(bar, terminal, available, resize) {
  const [query, result, previous, next, closeButton] = bar.children;
  bindMessage(query, "terminal.find_query", undefined, "aria-label");
  bindMessage(query, "terminal.find_query", undefined, "placeholder");
  bindMessage(previous, "editor.find_previous");
  bindMessage(next, "editor.find_next");
  bindMessage(closeButton, "editor.find_close", undefined, "aria-label");
  bindMessage(closeButton, "editor.find_close", undefined, "title");
  let composing = false;
  let frame = 0;
  let matches = [];
  let index = -1;
  let anchor;
  let marking = false;
  let ownsSelection = false;

  const active = () => !bar.hidden && available();

  function mark(match) {
    if (match && ownsSelection) {
      const selection = terminal.getSelectionPosition();
      if (selection?.start.x === match.column && selection.start.y === match.row &&
          selection.end.x === match.endColumn && selection.end.y === match.endRow) return;
    }
    marking = true;
    if (match) terminal.select(match.column, match.row, match.length);
    else if (ownsSelection) terminal.clearSelection();
    ownsSelection = Boolean(match);
    marking = false;
  }

  function remember(match) {
    anchor?.marker?.dispose();
    anchor = undefined;
    if (!match) return;
    const buffer = terminal.buffer.active;
    const marker = buffer.type === "normal"
      ? terminal.registerMarker(match.firstRow - buffer.baseY - buffer.cursorY) : undefined;
    anchor = { marker, firstRow: match.firstRow, offset: match.offset, type: buffer.type };
  }

  function display(reveal, highlight) {
    const match = matches[index];
    previous.disabled = next.disabled = composing || !matches.length;
    let key = query.value ? "editor.find_empty" : null;
    if (matches.length) key = match ? "editor.find_position" : "terminal.find_count";
    bindMessage(result, key, { current: index + 1, count: matches.length });
    if (reveal && match) {
      const { viewportY } = terminal.buffer.active;
      if (match.row < viewportY || match.endRow >= viewportY + terminal.rows) {
        terminal.scrollToLine(Math.max(0, match.row - Math.floor(terminal.rows / 2)));
      }
    }
    if (highlight) mark(match);
  }

  function collect() {
    const buffer = terminal.buffer.active;
    matches = findTerminalMatches(buffer, terminal.cols, query.value);
    index = anchor?.type === buffer.type
      ? matches.findIndex(match => match.firstRow === (anchor.marker?.line ?? anchor.firstRow) &&
        match.offset === anchor.offset) : -1;
  }

  function updateQuery() {
    if (!active() || composing) return;
    collect();
    index = matches.length ? 0 : -1;
    remember(matches[index]);
    display(true, true);
  }

  function move(direction) {
    if (!active() || composing) return;
    collect();
    if (matches.length) {
      index = index < 0 ? (direction > 0 ? 0 : matches.length - 1)
        : (index + direction + matches.length) % matches.length;
    }
    remember(matches[index]);
    display(true, true);
    query.focus({ preventScroll: true });
  }

  function refresh() {
    if (frame || !active() || !query.value) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      if (!active() || composing) return;
      collect();
      if (index < 0) remember();
      display(false, ownsSelection);
    });
  }

  function focus() {
    if (!available()) return;
    if (bar.hidden) terminal.focus();
    else query.focus({ preventScroll: true });
  }

  function close() {
    bar.hidden = true;
    composing = false;
    remember();
    mark();
    matches = [];
    index = -1;
    focus();
  }

  const listeners = [
    terminal.onWriteParsed(refresh), terminal.onResize(refresh),
    terminal.buffer.onBufferChange(() => {
      remember();
      mark();
      refresh();
    }),
    terminal.onSelectionChange(() => { if (!marking) ownsSelection = false; }),
  ];
  query.addEventListener("input", event => { if (!event.isComposing) updateQuery(); });
  query.addEventListener("compositionstart", () => {
    composing = true;
    previous.disabled = next.disabled = true;
  });
  query.addEventListener("compositionend", () => {
    composing = false;
    updateQuery();
  });
  query.addEventListener("blur", () => {
    if (!composing) return;
    composing = false;
    updateQuery();
  });
  bar.addEventListener("keydown", event => {
    if (composing || event.isComposing || event.keyCode === 229) return;
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      close();
    } else if (event.target === query && event.key === "Enter") {
      event.preventDefault();
      move(event.shiftKey ? -1 : 1);
    }
  });
  previous.onclick = () => move(-1);
  next.onclick = () => move(1);
  closeButton.onclick = close;

  return {
    refresh, focus,
    open() {
      if (!available()) return false;
      if (bar.hidden) {
        bar.hidden = false;
        resize();
        updateQuery();
      }
      focus();
      query.select();
      return true;
    },
    dispose() {
      cancelAnimationFrame(frame);
      remember();
      for (const listener of listeners) listener.dispose();
    },
  };
}
