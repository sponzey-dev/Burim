const position = /(?:#L|:)(\d+)(?:(?:C|:)(\d+))?(?:-L?\d+)?$/i;
const unsafe = /[\\\x00-\x1f\x7f\u202a-\u202e\u2066-\u2069]/;

// Terminal output is untrusted, including the hidden URI behind an OSC 8 label.
export function terminalTarget(raw, root, home) {
  if (!raw || raw.length > 8192 || unsafe.test(raw)) return;
  try {
    if (/^https?:\/\//i.test(raw)) {
      const url = new URL(raw);
      if (!url.username && !url.password && url.hostname) return { web: url.href };
      return;
    }
    const at = position.exec(raw);
    let path = at ? raw.slice(0, at.index) : raw;
    if (/^file:/i.test(path)) {
      const file = new URL(path);
      if (file.host || file.search || !/^file:\//i.test(path)) return;
      path = file.pathname;
    } else if (/^[a-z][\w+.-]*:/i.test(path)) return;
    path = decodeURIComponent(path);
    if (unsafe.test(path) || path.startsWith("//") || path.split("/").includes("..")) return;
    if (path.startsWith("~/")) {
      if (!home) return { external: path };
      path = home.replace(/\/$/, "") + path.slice(1);
    }
    if (path.startsWith("/")) {
      const prefix = root.replace(/\/$/, "") + "/";
      if (!path.startsWith(prefix)) return { external: path };
      path = path.slice(prefix.length);
    }
    path = path.split("/").filter(part => part && part !== ".").join("/");
    if (!path) return;
    const target = { path };
    if (at) {
      target.line = Number(at[1]);
      if (at[2]) target.column = Number(at[2]);
    }
    return target;
  } catch {
    return;
  }
}

// Collect only the hovered logical line and bound the cost of huge pasted logs.
function terminalLine(terminal, y) {
  const buffer = terminal.buffer.active;
  const cell = buffer.getNullCell();
  let row = y - 1;
  while (row > 0 && buffer.getLine(row)?.isWrapped) {
    if ((y - row) * terminal.cols > 8192) return;
    row--;
  }
  let text = "";
  const cells = [];
  for (; row < buffer.length; row++) {
    const line = buffer.getLine(row);
    const next = buffer.getLine(row + 1);
    const wrap = next?.isWrapped;
    let end = Math.min(terminal.cols, line.length);
    if (wrap && end && next.getCell(0, cell)?.getWidth() === 2 &&
        line.getCell(end - 1, cell)?.getWidth() === 1 && !cell.getChars()) end--;
    for (let x = 0; x < end; x++) {
      const glyph = line.getCell(x, cell);
      const width = glyph.getWidth();
      if (!width) continue;
      const chars = glyph.getChars() || " ";
      const point = { x: x + 1, y: row + 1, width };
      for (let i = 0; i < chars.length; i++) cells.push(point);
      text += chars;
      if (text.length > 8192) return;
    }
    if (!wrap) return { text: text.trimEnd(), cells };
  }
}

function trimEnd(text) {
  text = text.replace(/[.,;:!?，。]+$/u, "");
  for (const [left, right] of [["(", ")"], ["[", "]"], ["{", "}"]]) {
    let extra = text.split(right).length - text.split(left).length;
    while (extra-- > 0 && text.endsWith(right)) text = text.slice(0, -1);
  }
  return text;
}

export function terminalLinks(terminal, y, root) {
  const line = terminalLine(terminal, y);
  if (!line) return [];
  const links = [];
  let consumed = 0;
  // Keep paths with spaces together when quoted, in Markdown or under the project root.
  const tokens = /\[[^\]\n]*\]\(([^)\n]+)\)|([`"'])([^`"']+)\2|[^\s<>"'`]+/gu;
  for (const match of line.text.matchAll(tokens)) {
    const quoted = match[1] ?? match[3];
    let text = quoted ?? match[0].replace(/^[([{]+/, "");
    const offset = match.index + (match[1] ? match[0].indexOf("](") + 2 : match[3] ? 1 : match[0].length - text.length);
    if (!quoted) {
      if (line.text.startsWith(root + "/", offset)) {
        text = root + line.text.slice(offset + root.length).match(/^[^\s<>"'`]+/u)[0];
      }
      text = trimEnd(text);
    }
    if (offset < consumed || (!quoted && /^[^/@]+@[^/]+$/.test(text))) continue;
    const target = terminalTarget(text, root);
    if (!target) continue;
    if (target.path && !/^(?:file:|\.?\/)/i.test(text) &&
        !/(?:^|\/)(?:Makefile|Dockerfile|README|LICENSE)$|\.[\p{L}][\p{L}\d_-]{0,15}$/u.test(target.path)) continue;
    // When Markdown is printed literally, both the label and its destination are clickable.
    const first = line.cells[match[1] ? match.index : offset];
    const last = line.cells[match[1] ? match.index + match[0].length - 1 : offset + text.length - 1];
    if (!first || !last || y < first.y || y > last.y) continue;
    consumed = offset + text.length;
    links.push({ text, range: {
      start: { x: first.x, y: first.y }, end: { x: last.x + last.width - 1, y: last.y },
    } });
  }
  return links;
}

export function bindTerminalLinks(terminal, root, open) {
  const element = terminal.element;
  const listeners = new AbortController();
  const capture = { signal: listeners.signal, capture: true };
  const primary = e => e.button === 0 && !e.ctrlKey && !e.altKey && !e.shiftKey;
  let hovered, pressed;
  const actions = {
    hover(event, text) {
      hovered = text;
      element.title = text;
    },
    leave() {
      hovered = undefined;
      element.removeAttribute("title");
    },
    activate(event, text) {
      if (primary(event) && !terminal.hasSelection()) open(terminalTarget(text, root), text);
    },
  };
  terminal.options.linkHandler = { ...actions, allowNonHttpProtocols: true };
  const provider = terminal.registerLinkProvider({
    provideLinks(y, callback) {
      callback(terminalLinks(terminal, y, root).map(link => ({ ...link, ...actions })));
    },
  });

  // Mouse-tracking TUIs otherwise receive the same click and open their own viewer.
  element.addEventListener("mousedown", event => {
    pressed = undefined;
    if (!hovered || !primary(event) || terminal.modes.mouseTrackingMode === "none") return;
    pressed = { text: hovered, x: event.clientX, y: event.clientY };
    event.stopImmediatePropagation();
    event.preventDefault();
  }, capture);
  element.addEventListener("mouseup", event => {
    const start = pressed;
    pressed = undefined;
    if (!start || event.button !== 0) return;
    event.stopImmediatePropagation();
    if (start.text === hovered && Math.hypot(start.x - event.clientX, start.y - event.clientY) < 5) {
      actions.activate(event, start.text);
    }
  }, capture);
  const cancel = () => { pressed = undefined; };
  element.addEventListener("mouseleave", cancel, capture);
  window.addEventListener("blur", cancel, capture);
  return () => {
    listeners.abort();
    provider.dispose();
    terminal.options.linkHandler = null;
    actions.leave();
  };
}

export function linkWarning(element) {
  let timer;
  function hide() {
    clearTimeout(timer);
    element.hidden = true;
  }
  return {
    hide,
    show() {
      clearTimeout(timer);
      element.hidden = false;
      timer = setTimeout(hide, 5000);
    },
  };
}
