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

test("release links keep both the disk image and the extensionless checksum destination", async t => {
  const dir = "target/local-release/v0.3.2/";
  const dmg = dir + "Burim_0.3.2_macos_arm64.dmg";
  const sums = dir + "SHA256SUMS";
  const links = await read(t, `[DMG 다운로드](${dmg}) · [체크섬](${sums})`, 140);
  assert.deepEqual(links.map(link => terminalTarget(link.text, root)), [{path:dmg}, {path:sums}]);
  assert.deepEqual(await read(t, "[외부](../other) [명령](javascript:alert(1))"), []);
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
  terminal.modes.mouseTrackingMode = "none";
  terminal.hasSelection = () => true;
  mouse("mousedown");
  mouse("mouseup");
  handler.activate({button:0}, "README.md");
  assert.equal(opened.length, 1);
  terminal.hasSelection = () => false;
  handler.activate({button:0}, "README.md");
  assert.deepEqual(opened[1], {path:"README.md"});
  assert.equal(forwarded, 2);
  release();
  assert.ok(disposed);
  mouse("mousedown");
  assert.equal(forwarded, 3);
});

test("resizing reflows a wide Markdown link without capturing its neighbors", async t => {
  const terminal = new xterm.Terminal({cols: 70, rows: 12});
  t.after(() => terminal.dispose());
  const text = "결과 [문서](<docs/v2(ko).md>) 끝";
  await new Promise(resolve => terminal.write(text + "\r\n", resolve));
  for (const width of [70, 12, 40]) {
    terminal.resize(width, 12);
    const links = terminalLinks(terminal, 1, root);
    assert.deepEqual(links.map(link => link.text), ["docs/v2(ko).md"]);
    const { start, end } = links[0].range;
    assert.equal(start.x, 6);
    assert.equal((end.y - 1) * width + end.x, text.length + 4 - 2);
    assert.deepEqual(terminalLinks(terminal, end.y, root), links);
  }
});

test("Codex local host file links resolve only for this Mac, including nested and hidden paths", async t => {
  const project = "/tmp/Example Project";
  const local = "my-mac.local";
  for (const path of ["products/example/desktop/README.md", ".tasks/task0099-0001.md", ".tasks/task0100-0001.md"]) {
    const address = encodeURI(project + "/" + path);
    const raw = "file://MY-MAC.local" + address;
    assert.deepEqual(terminalTarget(raw, project, undefined, local), { path });
    assert.deepEqual(terminalTarget("file://localhost" + address, project), { path });
    assert.deepEqual(terminalTarget("file://" + address, project), { path });
    assert.equal(terminalTarget(raw, project), undefined);
    assert.equal((await read(t, raw))[0].text, raw);
  }
  assert.deepEqual(terminalTarget("file://my-mac.local/tmp/a%23b.md#L10", root, undefined, local), { external:"/tmp/a#b.md" });
  for (const invalid of ["other.local", "my-mac.local.evil", "my-mac", "name@my-mac.local", "my-mac.local:8"]) {
    assert.equal(terminalTarget("file://" + invalid + "/tmp/a.md", root, undefined, local), undefined);
  }
  for (const path of ["//tmp/image.png", "/tmp/%2e%2e/file.md", "/tmp/%00", "/tmp/a.md?query"]) {
    assert.equal(terminalTarget("file://" + local + path, root, undefined, local), undefined);
  }
});

test("terminal Markdown keeps balanced destinations, angle paths and adjacent labels intact", async t => {
  const text = "[설명](docs/v2(ko).md)[웹](https://example.org/a(b)) [파일](<docs/a b.md>)";
  const links = await read(t, text);
  assert.deepEqual(links.map(l => l.text), ["docs/v2(ko).md", "https://example.org/a(b)", "docs/a b.md"]);
  assert.equal(links[0].range.end.x + 1, links[1].range.start.x);
  assert.equal(links[2].range.end.x, text.length + 5);
  assert.deepEqual((await read(t, "[file](docs/v2(한글).md) 다음", 12, 2)).map(l=>l.text), ["docs/v2(한글).md"]);
  assert.deepEqual(await read(t, "[read](https://example.org/missing(inner)"), []);
  assert.deepEqual(await read(t, "[file](other://place/a(test).md)"), []);
});

test("positions, punctuation and literal percent names do not lose their destination", async t => {
  const text = "src/a.ts:11:7-12:9 docs/100%.md (https://example.org/a(b)?q=%23#top).";
  assert.deepEqual((await read(t,text)).map(l=>terminalTarget(l.text,root)), [
    {path:"src/a.ts",line:11,column:7}, {path:"docs/100%.md"}, {web:"https://example.org/a(b)?q=%23#top"}
  ]);
  for (const raw of ["file:///tmp/100%.md", "file:///tmp/%FF.md", "file://other.local/tmp/doc.md"]) {
    assert.equal(terminalTarget(raw, root), undefined);
  }
  assert.deepEqual(terminalTarget("docs/%2520.md",root),{path:"docs/%20.md"});
});
