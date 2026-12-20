import assert from "node:assert/strict";
import test from "node:test";
import { changesForPath, lineRange, sameChange, reviewQueue } from "./git-review.js";

test("an index version and a saved version can share a path without sharing selection", () => {
  const key = { path: "src/config.ts", staged: true };
  assert.ok(sameChange(key, { ...key, status: "modified" }));
  assert.ok(!sameChange(key, { ...key, staged: false }));
  assert.ok(!sameChange(key, { ...key, path: "other/config.ts" }));
});

test("source selection requires the same clean version and current line", () => {
  const line = { base: "a", number: 2, text: "한글" };
  const source = "😀\n한글\n";
  assert.deepEqual(lineRange(source, "a", false, line), { start: 3, end: 5 });
  assert.equal(lineRange(source, "a", true, line), null);
  assert.equal(lineRange(source, "b", false, line), null);
  assert.equal(lineRange(source, "a", false, { ...line, number: null }), null);
  assert.equal(lineRange(source, "a", false, { ...line, text: "other" }), null);
});

test("pending events collapse into one read, late results cannot overwrite another project", async () => {
  const seen = [], pending = [];
  const request = reviewQueue(id => new Promise(resolve => pending.push([id, resolve])),
    (id, data) => seen.push([id, data]));
  request("A");
  request("A");
  request("B");
  assert.equal(pending.length, 1);
  pending.shift()[1]("late");
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(pending[0][0], "B");
  pending.shift()[1]("selected");
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(seen, [["B", "selected"]]);
});

test("recent changes select both versions, scoped paths and confirmed rename sources", () => {
  const index = { path: "src/app.ts", previous: "old.ts", staged: true };
  const disk = { path: "src/app.ts", staged: false };
  const entries = [index, disk, { path: "other/app.ts", staged: true }];
  assert.deepEqual(changesForPath(entries, "src/app.ts"), [index, disk]);
  assert.deepEqual(changesForPath(entries, "old.ts"), [index]);
  assert.deepEqual(changesForPath(entries, "app.ts"), []);
});
