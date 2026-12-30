import test from "node:test";
import assert from "node:assert/strict";
import { createSearchRequest, searchResultRange } from "./workspace-search.js";

test("only the latest workspace search may publish a result or failure", async () => {
  const calls = [];
  const states = [];
  const request = createSearchRequest((command, args) => {
    if (command === "editor_cancel_search") {
      calls.push({ cancel: args.request });
      return Promise.resolve();
    }
    return new Promise((resolve, reject) => calls.push({ args, resolve, reject }));
  }, (...state) => states.push(state));
  const first = request.run(1, "한글");
  const next = request.run(2, "foo");
  calls[1].resolve({ hits: ["latest"] });
  calls[0].reject(new Error("old"));
  await Promise.all([first, next]);
  assert.deepEqual(states, [["loading"], ["loading"], ["results", { hits: ["latest"] }]]);
  assert.deepEqual(calls.map(call => call.args.id), [1, 2]);

  const closed = request.run(2, "old");
  request.invalidate();
  calls[2].resolve({ hits: ["ignored"] });
  await closed;
  assert.deepEqual(states.at(-1), ["loading"]);
  assert.ok(calls[3].cancel > calls[2].args.request);
});

test("result ranges use UTF-16 columns and reject stale or shifted matches", () => {
  const original = "first line\n🙂한글 a.b Foo\nFoo";
  assert.deepEqual(searchResultRange(original, { line: 2, column: 2 }, "한글"), { start: 13, end: 15 });
  assert.deepEqual(searchResultRange(original, { line: 3, column: 0 }, "foo"), { start: 24, end: 27 });
  assert.equal(searchResultRange(original.replace("🙂", "🙂!"), { line: 2, column: 2 }, "한글"), null);
  assert.equal(searchResultRange(original, { line: 5, column: 0 }, "foo"), null);
  assert.equal(searchResultRange(original, { line: 2, column: 0 }, "first"), null);
});

test("workspace preview starts empty, selects all eligible files and never writes", async () => {
  const { selectionTotals } = await import("./workspace-replace.js");
  const files = [{ changes: 202 }, { changes: 2 }, { changes: 0 }, { changes: 3, reason: "dirty" }];
  assert.deepEqual(selectionTotals(files), { count: 0, changes: 0, eligible: 2 });
  files[0].selected = true;
  assert.deepEqual(selectionTotals(files), { count: 1, changes: 202, eligible: 2 });
  for (const file of files) file.selected = true;
  assert.deepEqual(selectionTotals(files), { count: 2, changes: 204, eligible: 2 });
  for (const file of files) file.selected = false;
  assert.equal(selectionTotals(files).changes, 0);

  const calls = [], results = [];
  const request = createSearchRequest((command, args) =>
    new Promise(resolve => calls.push({ command, args, resolve })),
    (state, result) => { if (result) results.push(result); });
  const old = request.run(1, "foo", { replacement: "bar" });
  const latest = request.run(2, "foo", { replacement: "" });
  calls[1].resolve("delete");
  calls[0].resolve("old");
  await Promise.all([old, latest]);
  const pending = request.run(2, "foo", { replacement: "bar" });
  request.invalidate();
  calls[2].resolve("closed");
  await pending;
  assert.deepEqual(results, ["delete"]);
  assert.deepEqual(calls.map(c => c.command), [...Array(3).fill("editor_replace_preview"), "editor_cancel_search"]);
  assert.equal(calls[1].args.replacement, "");
});

test("replacement rechecks other tabs and drafts, releases locks and stays with the approved project", async () => {
  const { applyFiles, editState } = await import("./workspace-replace.js");
  const space = path => ({ path, items: [], opening: new Map() });
  const a = space("/a/api"), b = space("/b/api"), parent = space("/a");
  a.id = 1;
  let locked = false, active = a;
  parent.items.push({ kind: "editor", path: "api/ok", busy: () => locked, dirty: () => false,
    lockPath: value => { locked = value; } });
  const drafts = [{ draft: { target: "/a/api/draft" } }];
  const editing = (origin, path) => editState(origin, path, [a, b, parent], drafts);
  assert.equal(editing(a, "draft").reason, "dirty");
  assert.equal(editing(b, "draft").reason, undefined);
  const files = ["ok", "edited", "failed"].map(path => ({ path, changes: 2 }));
  const calls = [];
  const result = await applyFiles({ origin: a, args: { id: 1 }, files }, editing, async (command, { file, id }) => {
    calls.push([command, id, file.path]);
    if (file.path === "failed") throw Error("write");
    assert.ok(locked);
    active = b;
    parent.items.push({ kind: "editor", path: "api/edited", busy: () => false, dirty: () => true });
    return "saved";
  });
  assert.deepEqual(calls, [["editor_replace_file", 1, "ok"], ["editor_replace_file", 1, "failed"]]);
  assert.equal(active, b);
  assert.deepEqual(result.rows.map(row => row.reason), ["saved", "dirty", "failed"]);
  assert.deepEqual(result.retry, ["edited", "failed"]);
  assert.equal(result.changes, 2);
  assert.ok(!locked && !a.mutating && !parent.mutating);
});

test("a busy editor, a retained draft and a new unsaved edit never reach the writer", async () => {
  const { applyFiles, editState } = await import("./workspace-replace.js");
  const origin = { path: "/a/api", opening: new Map(), items: [
    { kind: "editor", path: "composing", busy: () => true },
    { kind: "editor", path: "alias", target: "/a/api/edited", busy: () => false, dirty: () => true },
  ] };
  const editing = (space, path) => editState(space, path, [origin], [{ root: "/a/api", path: "draft" }]);
  const files = ["composing", "draft", "edited"].map(path => ({ path, changes: 2 }));
  let writes = 0;
  const result = await applyFiles({ origin, args: { id: 1 }, files }, editing, () => { writes++; });
  assert.equal(writes, 0);
  assert.equal(result.skipped, 3);
  assert.equal(result.changes, 0);
});
