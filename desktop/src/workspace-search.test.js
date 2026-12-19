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
