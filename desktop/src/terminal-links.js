import { decodeLocalPath, unsafeLink, webTarget } from "./link-target.js";

const position = /(?:#L|:)(\d+)(?:(?:C|:)(\d+))?(?:-L?\d+(?:[C:]\d+)?)?$/i;

// Parse before URL normalization can discard parent segments. Resolve named
// hosts only at activation, never when xterm asks what is under the pointer.
const fileAddress = /^file:(?:\/\/([a-z\d._-]*))?(\/[^?#]*)$/i;
export function namedFileHost(raw) {
  const host = fileAddress.exec(raw.replace(position, ""))?.[1];
  return host && host.toLowerCase() !== "localhost" ? host : undefined;
}

// Terminal output is untrusted, including the hidden URI behind an OSC 8 label.
export function terminalTarget(raw, root, home, localHost) {
  if (!raw || raw.length > 8192 || unsafeLink.test(raw)) return;
  try {
    if (/^https?:/i.test(raw)) return webTarget(raw);
    const at = position.exec(raw);
    let path = at ? raw.slice(0, at.index) : raw;
    if (/^file:/i.test(path)) {
      const file = fileAddress.exec(path);
      if (!file) return;
      const host = file[1]?.toLowerCase();
      if (host && host !== "localhost" && host !== localHost?.toLowerCase()) return;
      path = decodeURIComponent(file[2]);
    } else {
      if (/^[a-z][\w+.-]*:/i.test(path)) return;
      path = decodeLocalPath(path);
    }
    if (unsafeLink.test(path) || path.startsWith("//") || path.split("/").includes("..")) return;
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

// Printed Markdown can contain spaces and nested parentheses. Consume the
// entire destination before looking for the next link, even if it is blocked.
function markdownEnd(line, start) {
  if (line[start] === "<") {
    const end = line.indexOf(">)", start + 1);
    return end < 0 ? -1 : end + 1;
  }
  let depth = 1;
  for (let i = start; i < line.length; i++) {
    if (line[i] === "(") depth++;
    if (line[i] === ")" && --depth === 0) return i;
  }
  return -1;
}

export function terminalLinks(terminal, y, root) {
  const line = terminalLine(terminal, y);
  if (!line) return [];
  const links = [];
  const tokens = /(\[[^\]\n]*\]\()|([`"'])([^`"']+)\2|[^\s<>"'`]+/gu;
  let match;
  while ((match = tokens.exec(line.text))) {
    let start = match.index, end = tokens.lastIndex;
    let text = match[0];
    if (match[1]) {
      const close = markdownEnd(line.text, end);
      if (close < 0) break;
      text = line.text.slice(end, close);
      if (text.startsWith("<")) text = text.slice(1, -1);
      tokens.lastIndex = end = close + 1;
    } else if (match[2]) {
      text = match[3];
      start++;
      end--;
    } else {
      text = text.replace(/^[([{]+/, "");
      start = end - text.length;
      if (line.text.startsWith(root + "/", start)) {
        text = root + line.text.slice(start + root.length).match(/^[^\s<>"'`]+/u)[0];
        tokens.lastIndex = start + text.length;
      }
      text = trimEnd(text);
      if (/^[^/@]+@[^/]+$/.test(text)) continue;
      end = start + text.length;
    }
    const target = terminalTarget(text, root);
    if (!target && !namedFileHost(text)) continue;
    // A Markdown destination is explicit even without an extension (e.g. SHA256SUMS).
    if (target?.path && !match[1] && !/^(?:file:|\.?\/)/i.test(text) &&
        !/(?:^|\/)(?:Makefile|Dockerfile|README|LICENSE)$|\.[\p{L}][\p{L}\d_-]{0,15}$/u.test(target.path)) continue;
    const first = line.cells[start];
    const last = line.cells[end - 1];
    if (!first || !last || y < first.y || y > last.y) continue;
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
