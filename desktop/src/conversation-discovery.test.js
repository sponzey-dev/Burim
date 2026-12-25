import test from "node:test";
import assert from "node:assert/strict";
import { discover, additions } from "./conversation-discovery.js";

test("opening and showing recent conversations share an in-flight scan, never a stale workspace", async () => {
  const a = { id: 1 }, spaces = new Map([[1, a]]);
  let calls = 0;
  const load = async () => ++calls;
  const first = discover(spaces, a, load);
  const recent = discover(spaces, a, load);
  assert.equal(await first, 1);
  assert.equal(await recent, 1);
  assert.equal(await discover(spaces, a, load), 2);
  const stale = discover(spaces, a, load);
  spaces.set(2, { id: 2 });
  assert.equal(await stale, null);
  const closed = discover(spaces, a, load);
  spaces.set(1, { id: 1 });
  assert.equal(await closed, null);
  assert.equal(calls, 4);
});

test("saved rows keep edits and pins, refreshed candidates do not duplicate an ID", () => {
  const x = { agent: "codex", id: "x", pinned: true };
  const y = { agent: "codex", id: "y" };
  const saved = [{ entry: x, input: {value: "draft"} }];
  assert.deepEqual(additions(saved, [y, x, y, { agent: "claude", id: "x" }]),
    [y, { agent: "claude", id: "x" }]);
  assert.equal(saved[0].input.value, "draft");
  assert.equal(x.pinned, true);
});

test("only an unambiguous complete result can continue without the picker", async () => {
  const { uniqueCandidate } = await import("./conversation-discovery.js");
  const x = { agent: "codex", id:"x", source:"rollout.jsonl" };
  assert.equal(uniqueCandidate({ entries: [x], partial: false }), x);
  assert.equal(uniqueCandidate({ entries: [x], partial: true }), null);
  assert.equal(uniqueCandidate({ entries: [x, {...x,id:"y"}], partial: false }), null);
  assert.equal(uniqueCandidate({ entries: [{ ...x, source: { state: "1", turns: "2" } }], partial: false }), null);
  assert.equal(uniqueCandidate({ entries: [], partial: false }), null);
});

test("a record without a local file can be opened but not assigned to an unidentified process", async () => {
  const { visibleForAssignment } = await import("./conversation-discovery.js");
  assert.equal(visibleForAssignment({ source: { state: "1", turns: "2" } }), false);
  assert.equal(visibleForAssignment({ source: "rollout.jsonl" }), true);
  assert.equal(visibleForAssignment({ id: "already-saved" }), true);
});
