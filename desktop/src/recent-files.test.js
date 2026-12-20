import test from "node:test";
import assert from "node:assert/strict";
import { RecentFiles, routeFileEvent } from "./recent-files.js";

const folder = id => ({ id, watchRevision: 4, recent: new RecentFiles(), frame: { hidden: true }, items: [] });
const path = "src/config.ts";
test("a hidden terminal-only workspace collects its own changes until closed", () => {
  const a = folder(1), b = folder(2);
  const open = new Map([[1, a], [2, b]]);
  const event = { id: 2, revision: 4, recent: { [path]: false } };
  assert.equal(routeFileEvent(open, event), b);
  assert.equal(b.recent.entries.has(path), true);
  assert.equal(a.recent.entries.size, 0);
  a.watchRevision = 5;
  assert.equal(routeFileEvent(open, event), b);
  open.delete(2);
  assert.equal(routeFileEvent(open, event), undefined);
  const reopened = folder(2);
  reopened.watchRevision = 5;
  open.set(2, reopened);
  assert.equal(routeFileEvent(open, event), undefined);
  assert.equal(reopened.recent.entries.size, 0);
});

test("repeated saves, deletion and recreation use one row, with a bounded history", () => {
  const r = new RecentFiles(2);
  r.add({ [path]: false, "b.ts": false });
  r.add({ [path]: true });
  assert.deepEqual([...r.entries], [["b.ts", false], [path, true]]);
  r.add({ [path]: false, "c.ts": false });
  assert.deepEqual([...r.entries], [[path, false], ["c.ts", false]]);
  r.add({ ".git/index": false, "../outside": true, "/root": false, "dir/.git/x": false });
  assert.equal(r.entries.size, 2);
  assert.ok(r.entries.has(path));
});

test("lost events keep known paths and mark a gap without inventing new entries", () => {
  const a = folder(4);
  a.recent.add({ [path]: false });
  routeFileEvent(new Map([[4, a]]), { id: 4, revision: 4, rescan: true, paths: ["not-recent"] });
  assert.equal(a.recent.gap, true);
  assert.deepEqual([...a.recent.entries.keys()], [path]);
});
