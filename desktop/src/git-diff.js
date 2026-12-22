import { fileTool } from "./controls.js";
import { bindMessage, t } from "./i18n.js";
import { inlineChanges } from "./git-inline.js";
import { colors, loadSyntax } from "./editor-structure.js";
import { highlightTree } from "@lezer/highlight";

// Parse the actual version, including omitted lines, but keep styles only for
// displayed rows. Offsets in the parser and DOM are both UTF-16 offsets.
export async function diffSyntax(path, source, rows, active = () => true, load = loadSyntax) {
  const spans = new Map();
  try {
    const grammar = await load(path, source);
    const parser = (grammar.language ?? grammar).parser;
    if (!parser || !active() || !rows.length) return spans;
    const text = source.replaceAll("\r\n","\n");
    const parse = parser.startParse(text);
    let tree, start = performance.now();
    while (!(tree = parse.advance())) {
      if (performance.now() - start < 10) continue;
      await new Promise(resolve => setTimeout(resolve,0));
      if (!active()) return spans;
      start = performance.now();
    }
    let number = 1, offset = 0;
    const visible = [];
    for (const row of rows) {
      while (number < row.number) {
        offset = text.indexOf("\n",offset) + 1;
        if (!offset) return spans;
        number++;
      }
      const end = offset + row.text.length;
      if (row.text && text.startsWith(row.text,offset) && (end === text.length || text[end] === "\n")) {
        visible.push({row,offset,end});
      }
    }
    if (!visible.length) return spans;
    let first = 0;
    highlightTree(tree, colors, (from,to,style) => {
      while (first < visible.length && visible[first].end <= from) first++;
      for (let i = first; i < visible.length && visible[i].offset < to; i++) {
        const {row,offset,end} = visible[i];
        if (!spans.has(row)) spans.set(row,[]);
        spans.get(row).push([Math.max(from,offset)-offset, Math.min(to,end)-offset, style]);
      }
    }, visible[0].offset, visible.at(-1).end);
  } catch {
    spans.clear();
  }
  return spans;
}

async function colorRows(path,source,rows,active) {
  const spans = await diffSyntax(path,source,rows,active);
  if (!active() || !spans.size) return;
  // A comparison can be the first tab, before CodeMirror has mounted its CSS.
  if (!document.getElementById("git-syntax")) {
    const sheet = element("style","",colors.module.getRules());
    sheet.id = "git-syntax";
    document.head.append(sheet);
  }
  const selection = document.getSelection();
  for (const [{code,text,ranges},styles] of spans) {
    if (selection && !selection.isCollapsed && selection.containsNode(code,true)) continue;
    code.replaceWith(codeText(text,ranges,styles));
  }
}

// Leave room in each half for a line number, sign, and ~32 code characters.
export function diffLayout(mode, width) {
  return mode === "auto" ? (width >= 640 ? "split" : "unified") : mode;
}

export function lineTotals(data) {
  if (!data) return null;
  let added = 0, removed = 0;
  for (const line of data.lines) {
    if (line.old == null) added++;
    else if (line.new == null) removed++;
  }
  return {added,removed};
}

export function changePosition(requested, count) {
  const index = Math.min(count - 1, Math.max(0, requested));
  return {index, previous: index > 0, next: index + 1 < count};
}

function element(tag, cls, text) {
  const el = document.createElement(tag);
  if (cls) el.className = cls;
  if (text != null) el.textContent = text;
  return el;
}

function codeText(source, ranges = [], styles = []) {
  const code = element("span", "git-code");
  let start = 0, index = 0;
  function append(parent,end) {
    while (start < end) {
      const style = styles[index];
      if (!style || start < style[0]) {
        const stop = style ? Math.min(end,style[0]) : end;
        parent.append(source.slice(start,stop));
        start = stop;
      } else {
        const stop = Math.min(end,style[1]);
        parent.append(element("span",style[2],source.slice(start,stop)));
        start = stop;
        if (start === style[1]) index++;
      }
    }
  }
  for (const [from,to] of ranges) {
    append(code,from);
    const mark = element("mark");
    append(mark,to);
    code.append(mark);
  }
  append(code,source.length);
  return code;
}

function diffLine(line, side, index, match, rows, jump) {
  const canJump = jump && side === "after" && line.new;
  const kind = !line.new ? "removed" : !line.old ? "added" : "context";
  // WebKit consumes drags inside native buttons. Keep the source selectable
  // and use the line number as the native keyboard target.
  const row = element("div", "git-line " + kind);
  row.dataset.side = side;
  row.style.setProperty("--pair", (match?.row ?? index) + 1);
  const text = element("span", "git-text");
  const code = codeText(line.text, match?.ranges);
  text.append(code);
  rows.push({code, text:line.text, ranges:match?.ranges, number:side === "before" ? line.old : line.new});
  if (line.ending === "none") {
    const end = element("small");
    bindMessage(end, "git.noNewline");
    text.append(end);
  } else if (line.ending === "CRLF") text.append(element("small", "", "CRLF"));
  const number = element(canJump ? "button" : "span", "new-number", line.new);
  row.append(element("span", "old-number", line.old), number,
    element("b", "", !line.new ? "−" : !line.old ? "+" : " "), text);
  if (canJump) {
    bindMessage(row, "git.jump", {number:line.new}, "title");
    bindMessage(number, "git.jump", {number:line.new}, "aria-label");
    row.onclick = event => {
      if (event.detail && !document.getSelection()?.isCollapsed) return;
      jump(line);
    };
  }
  return row;
}

export function createGitDiff(panel, body, navigate) {
  const tools = element("div", "git-tools");
  const modes = element("div", "git-modes");
  const count = element("output", "git-count");
  let mode = "auto";
  let changes = [];
  let index = -1;
  let anchor;
  let lastTop = 0;

  function control(icon, key, click) {
    const button = element("button");
    fileTool(button, icon, () => t(key));
    button.onclick = click;
    return button;
  }
  const prev = control("up", "review.prev", () => move(index - 1));
  const next = control("down", "review.next", () => move(index + 1));
  for (const name of ["auto", "unified", "split"]) {
    const button = control(name, "git." + name, () => {
      mode = name;
      layout();
    });
    modes.append(button);
  }
  const files = element("div", "git-files");
  const previousFile = control("previousFile", "git.previousFile", () => navigate(0));
  const nextFile = control("nextFile", "git.nextFile", () => navigate(1));
  files.append(previousFile, nextFile);
  function enableFiles([before,after]) {
    previousFile.disabled = !before;
    nextFile.disabled = !after;
  }
  const hunks = element("div", "git-hunks");
  hunks.append(prev,count,next);
  tools.append(files,hunks,modes);

  function select(requested) {
    const position = changePosition(requested, changes.length);
    changes[index]?.removeAttribute("aria-current");
    index = position.index;
    changes[index]?.setAttribute("aria-current", "true");
    count.textContent = (index + 1) + "/" + changes.length;
    prev.disabled = !position.previous;
    next.disabled = !position.next;
  }

  function align() {
    if (!anchor || !body.clientHeight) return;
    body.scrollTop = anchor.offsetTop - 8;
    lastTop = body.scrollTop;
  }
  function move(requested) {
    select(requested);
    anchor = changes[index];
    align();
  }
  function layout() {
    if (!panel.clientWidth) return;
    panel.dataset.layout = diffLayout(mode, panel.clientWidth);
    for (const button of modes.children) {
      button.setAttribute("aria-pressed", String(button.dataset.icon === mode));
    }
    align();
  }

  // Keep the actual line in view when wrapping changes its vertical offset.
  // The change list stays ordered in both layouts, even when paired rows move.
  body.onscroll = () => {
    const top = body.scrollTop;
    if (!body.clientHeight || top === lastTop || !changes.length) return;
    lastTop = top;
    const current = Math.max(0, lastAt(changes, top + 9));
    if (current !== index) select(current);
    const group = body.children[Math.max(0, lastAt(body.children, top + 9))];
    anchor = group;
    if (!group.classList.contains("git-change")) return;
    // Each side is ordered vertically, but a replacement starts the right
    // column back at the top. Either side can be empty at the reading line.
    const rows = group.children;
    const left = rows[lastAt(rows, top + 9, 0, group.beforeCount)];
    const right = rows[lastAt(rows, top + 9, group.beforeCount)];
    if (left || right) anchor = !left || (right && right.offsetTop >= left.offsetTop) ? right : left;
  };
  const observer = new ResizeObserver(layout);
  observer.observe(panel);

  let revision = 0;
  function render(blocks, jump, sources, entry) {
    const version = ++revision;
    const active = () => revision === version;
    const left = [], right = [];
    const fragment = document.createDocumentFragment();
    const budget = {remaining:2_000_000};
    const previousIndex = index;
    changes = [];
    for (const block of blocks) {
      if (block.gap) {
        fragment.append(element("div", "git-gap", "⋯"));
        continue;
      }
      const group = element("div", block.changed ? "git-change" : "git-context");
      if (block.changed) {
        group.beforeCount = block.before.length;
        changes.push(group);
      }
      const before = block.changed ? block.before : [block.line];
      const after = block.changed ? block.after : [block.line];
      const pairs = block.changed ? inlineChanges(block,budget) : null;
      before.forEach((line, i) => group.append(diffLine(line, "before", i, pairs?.get(line), left)));
      after.forEach((line, i) => group.append(diffLine(line, "after", i, pairs?.get(line), right, jump)));
      fragment.append(group);
    }
    body.replaceChildren(fragment);
    if (previousIndex < 0) body.scrollLeft = 0;
    move(previousIndex);
    if (sources && entry) {
      if (left.length) void colorRows(entry.previous ?? entry.path, sources[0], left, active);
      if (right.length) void colorRows(entry.path, sources[1], right, active);
    }
  }
  layout();
  select(-1);
  return {tools, render, enableFiles, dispose() { revision++; observer.disconnect(); }};
}

// Index of the last row starting at or above the reading position.
function lastAt(rows, top, start = 0, end = rows.length) {
  let lo = start, hi = end;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (rows[mid].offsetTop <= top) lo = mid + 1;
    else hi = mid;
  }
  return lo === start ? -1 : lo - 1;
}
