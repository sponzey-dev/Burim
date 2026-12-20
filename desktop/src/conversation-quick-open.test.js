import assert from "node:assert/strict";
import test from "node:test";
import { matchConversations } from "./conversation-quick-open.js";

const a = { name: "api", path: "/client-a/api" };
const b = { name: "api", path: "/client-b/api" };
const results = [
  { workspace: a, entry: { id: "a-1", name: "결제 확인", agent: "codex", confirmedAt: 50, pinned: false } },
  { workspace: b, entry: { id: "b-1", name: "결제 확인", agent: "claude", confirmedAt: 20, pinned: true } },
  { workspace: a, entry: { id: "a-2", name: null, agent: "codex", confirmedAt: null, pinned: true } },
  { workspace: b, entry: { id: "b-2", name: "Checkout", agent: "claude", confirmedAt: 60, pinned: false } },
];
const ids = query => matchConversations(results, query).map(({ entry }) => entry.id);

test("sorts pinned conversations first and by confirmation time within each group", () => {
  assert.deepEqual(ids(""), ["b-1", "a-2", "b-2", "a-1"]);
  assert.deepEqual(results.map(({ entry }) => entry.id), ["a-1", "b-1", "a-2", "b-2"]);
});

test("finds saved names, agents, and project names and paths", () => {
  assert.deepEqual(ids(" 결제 ".normalize("NFD")), ["b-1", "a-1"]);
  assert.deepEqual(ids("CHECKOUT"), ["b-2"]);
  assert.deepEqual(ids("codex"), ["a-2", "a-1"]);
  assert.deepEqual(ids("Claude Code"), ["b-1", "b-2"]);
  assert.deepEqual(ids("/client-b/api"), ["b-1", "b-2"]);
  assert.deepEqual(ids("api"), ["b-1", "a-2", "b-2", "a-1"]);
  assert.deepEqual(ids("missing"), []);
  const nested = {workspace: a, entry: {...results[0].entry, cwd: "/client-a/api/src/sub"}};
  assert.deepEqual(matchConversations([...results,nested], "src/sub"), [nested]);
});
