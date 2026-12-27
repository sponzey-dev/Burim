import test from "node:test";
import assert from "node:assert/strict";
import xterm from "@xterm/xterm";
import { terminalTarget, terminalLinks, bindTerminalLinks, linkWarning } from "./terminal-links.js";

test("each terminal hides its warning five seconds after the last failure", t => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const first = { hidden: true }, second = { hidden: true };
  const a = linkWarning(first), b = linkWarning(second);
  a.show();
  b.show();
  t.mock.timers.tick(4000);
  a.show();
  t.mock.timers.tick(1000);
  assert.equal(first.hidden, false);
  assert.equal(second.hidden, true);
  t.mock.timers.tick(4000);
  assert.equal(first.hidden, true);
  a.show();
  a.hide();
  assert.equal(first.hidden, true);
  t.mock.timers.tick(1000);
  a.show();
  t.mock.timers.tick(4000);
  assert.equal(first.hidden, false);
  a.hide();
});

const root = "/Users/me/내 프로젝트";
test("file URIs, project paths, line and column references retain the original project", () => {
  assert.deepEqual(terminalTarget("file://" + encodeURI(root) + "/사진%201.png", root), { path: "사진 1.png" });
  assert.deepEqual(terminalTarget(root + "/a.js:13:2", root), { path: "a.js", line: 13, column: 2 });
  assert.deepEqual(terminalTarget(root + "2/a.js", root), { external: root + "2/a.js" });
  assert.deepEqual(terminalTarget("file:///tmp/test%20file.png", root), { external: "/tmp/test file.png" });
  assert.deepEqual(terminalTarget("~/내 프로젝트/src/file.py:2", root, "/Users/me/"), { path: "src/file.py", line: 2 });
  assert.deepEqual(terminalTarget("~/Downloads/report.pdf", root), { external: "~/Downloads/report.pdf" });
  assert.deepEqual(terminalTarget("./src/a.js#L3", root), { path: "src/a.js", line: 3 });
  assert.deepEqual(terminalTarget("https://localhost:3000/a?b=4#L2", root), { web: "https://localhost:3000/a?b=4#L2" });
  for (const raw of ["javascript:alert(1)", "vscode://file/a", "data:text/html,x", "file://host/etc/file",
    "//host/file", "../a.js", "%2e%2e/a.js", "file:///tmp/%00", "https://user:secret@host", "https://", "a\nb"]) {
    assert.equal(terminalTarget(raw, root), undefined, raw);
  }
});

async function read(t, text, cols = 110, y = 1) {
  const terminal = new xterm.Terminal({cols, rows: 12});
  t.after(() => terminal.dispose());
  await new Promise(resolve => terminal.write(text, resolve));
  return terminalLinks(terminal, y, root);
}

test("plain output, Markdown, quoted spaces and paired URL punctuation", async t => {
  const links = await read(t, '결과 [화면](docs/내 그림.png) `src/a b.js:6` (https://example.org/a(b)). README.md');
  assert.deepEqual(links.map(link => link.text), ["docs/내 그림.png", "src/a b.js:6", "https://example.org/a(b)", "README.md"]);
  assert.equal(links[0].range.start.x, 6);
  assert.deepEqual((await read(t, root + '/src/a.js:2')).map(l => l.text), [root + '/src/a.js:2']);
  assert.deepEqual(await read(t, '1.2.3 foo@example.org ftp://bad/foo.png javascript:bad.js'), []);
});

test("a wrapped link maps UTF-16 and wide glyphs to inclusive xterm cells", async t => {
  const [link] = await read(t, "한글 src/가.js:2", 8, 2);
  assert.equal(link.text, "src/가.js:2");
  assert.deepEqual(link.range, { start: { x: 6, y: 1 }, end: { x: 8, y: 2 } });
  assert.deepEqual((await read(t, "한글 https://example.org/한글\r\nend", 10, 3)).map(l=>l.text), ["https://example.org/한글"]);
});

test("ordinary TUI clicks are preserved and only a completed link click is intercepted", t => {
  const element = new EventTarget();
  element.removeAttribute = () => {};
  const previous = globalThis.window;
  globalThis.window = new EventTarget();
  t.after(() => {
    if (previous) globalThis.window = previous;
    else delete globalThis.window;
  });
  let forwarded = 0, disposed = false;
  const opened = [];
  const terminal = {
    element, options: {}, modes: { mouseTrackingMode: "drag" }, hasSelection: () => false,
    registerLinkProvider: () => ({ dispose() { disposed = true; } }),
  };
  const release = bindTerminalLinks(terminal, root, target => opened.push(target));
  const handler = terminal.options.linkHandler;
  const mouse = (type, x = 0) => element.dispatchEvent(Object.assign(new Event(type, {cancelable:true}),
    {button:0, clientX:x, clientY:1}));
  element.addEventListener("mousedown", () => forwarded++);
  mouse("mousedown");
  mouse("mouseup");
  handler.hover({}, "file:///tmp/a.png");
  mouse("mousedown");
  mouse("mouseup", 16);
  assert.deepEqual(opened, []);
  mouse("mousedown");
  mouse("mouseup");
  assert.deepEqual(opened, [{external:"/tmp/a.png"}]);
  assert.equal(forwarded, 1);
  release();
  assert.ok(disposed);
  mouse("mousedown");
  assert.equal(forwarded, 2);
});
