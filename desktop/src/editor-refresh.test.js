import test from "node:test";
import assert from "node:assert/strict";
import { affectsDocument, observeDocument } from "./editor-refresh.js";

test("events affect only the open path, its resolved file or a replaced parent", () => {
  const hit = path => affectsDocument(["docs/x.md", "real/y.md"], new Set([path]));
  assert.ok(hit("docs/x.md"));
  assert.ok(hit("real/y.md"));
  assert.ok(hit("docs"));
  assert.ok(!hit("doc"));
  assert.ok(!hit("docs/z.md"));
});

function fixture() {
  const state = { dirty: false, busy: false, values: [], errors: [], reads: [] };
  state.observer = observeDocument({
    read: () => new Promise(resolve => state.reads.push(resolve)),
    dirty: () => state.dirty, blocked: () => state.busy,
    apply: data => state.values.push(data.text),
    notice: status => state.errors.push(status),
  });
  return state;
}
const change = text => ({ event: "changed", text, base: text });
test("late reads cannot replace edits or retained drafts, a clean buffer can then catch up", async () => {
  const s = fixture();
  const result = s.observer.check();
  s.dirty = true;
  s.reads[0](change("disk"));
  await result;
  assert.deepEqual(s.values, []);
  assert.equal(s.errors.at(-1), "changed");
  s.dirty = false;
  const next = s.observer.check();
  s.reads[1](change("disk"));
  await next;
  assert.deepEqual(s.values, ["disk"]);
  assert.equal(s.errors.at(-1), null);
});

test("coalesce replacements and discard stale and disposed reads", async () => {
  const s = fixture();
  const done = s.observer.check();
  s.observer.check();
  s.observer.check();
  assert.equal(s.reads.length, 1);
  s.reads[0](change("old"));
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(s.reads.length, 2);
  s.reads[1](change("latest"));
  await done;
  assert.deepEqual(s.values, ["latest"]);
  const late = s.observer.check();
  s.observer.dispose();
  s.reads[2](change("closed"));
  await late;
  assert.deepEqual(s.values, ["latest"]);
});

test("IME and saving defer reads, missing files keep the original display", async () => {
  const s = fixture();
  const first = s.observer.check();
  s.busy = true;
  s.reads[0](change("old"));
  await first;
  await s.observer.check();
  assert.deepEqual(s.values, []);
  assert.equal(s.reads.length, 1);
  s.busy = false;
  const finish = s.observer.resume();
  s.reads[1]({ event: "missing" });
  await finish;
  assert.deepEqual(s.errors, ["missing"]);
  assert.deepEqual(s.values, []);
});

test("a save finished before an older read returns cannot roll the editor back", async () => {
  const s = fixture();
  const first = s.observer.check();
  s.busy = true;
  s.observer.invalidate();
  s.busy = false;
  s.observer.resume();
  s.reads[0](change("before save"));
  await new Promise(resolve => setImmediate(resolve));
  s.reads[1]({ event: "unchanged" });
  await first;
  assert.deepEqual(s.values, []);
  assert.deepEqual(s.errors, [null]);
});
