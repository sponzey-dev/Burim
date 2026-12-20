import { test } from "node:test";
import assert from "node:assert/strict";
import { draftAction, saveView, risks, needsConfirmation, mergeSave, recoverCodex } from "./conversation-save.js";

test("an unreported Codex tab probes once, then retries on save and clears the pending state", async () => {
  const agent = observed("unknown", { canAssign: true, id: null, revision: 0 });
  agent.pendingName = "draft";
  let calls = 0;
  const probe = async args => {
    assert.deepEqual(args, {terminal: 5, pid: 42, started: "a", revision: 0});
    return ++calls > 1;
  };
  const first = recoverCodex(agent, probe);
  assert.equal(recoverCodex(agent, probe, true), first);
  assert.equal(await first, false);
  assert.equal(await recoverCodex(agent, probe), false);
  assert.equal(await recoverCodex(agent, probe, true), true);
  mergeSave(agent, observed("saved", { recovered: true, revision: 1 }));
  assert.equal(recoverCodex(agent, probe, true), undefined);
  assert.equal(calls, 2);
  assert.equal(agent.pendingName, "draft");
  assert.equal(draftAction(agent), "confirm");
  agent.conversation = { id: "x", name: "draft" };
  assert.equal(draftAction(agent), "unchanged");
  delete agent.pendingName;
  assert.equal(saveView(agent, true).name, null);
  assert.equal(saveView(agent, true).state, "saved");
  assert.equal(saveView(agent, true).action, null);
});

test("a manually identified chat requires confirmation before applying a draft", () => {
  const a = observed("saved", { manual: true, revision: 1 });
  a.pendingBlank = 0;
  assert.equal(draftAction(a), "confirm");
  assert.equal(saveView(a, true).state, "manual");
  assert.equal(risks(a, true).length, 0);
  assert.equal(saveView(a, false).state, "unknown");
});

function observed(state, props = {}) {
  return { terminalId: 5, pid: 42, started: "a", name: "Codex", save: { state, id: "x", ...props } };
}

test("row actions follow the exact observation, independent of work and title", () => {
  const x = observed("failed", { retry: "x-key" });
  assert.equal(saveView(x, true).action, "retry");
  assert.equal(saveView(x, false).action, "find");
  assert.equal(saveView(observed("saved"), true).action, null);
  assert.equal(saveView(observed("unknown"), true).action, "find");
  x.retryError = { missing: true };
  assert.equal(saveView(x, true).state, "unknown");
  assert.equal(saveView(x, true).action, "find");
  x.pendingName = "new";
  mergeSave(x, observed("saved", { id: "y" }));
  assert.equal(x.pendingName, undefined);
  assert.equal(x.save.id, "y");
});

test("quit excludes only verified blank prompts without names, and tracks newly affected targets", () => {
  const blank = observed("pending", { empty: true });
  const saved = observed("saved");
  const pending = observed("pending");
  const failed = observed("failed", { retry: "x-key" });
  assert.deepEqual(risks(blank, true), []);
  assert.deepEqual(risks(saved, true), []);
  assert.equal(risks(blank, false).length, 1);
  blank.pendingName = "draft";
  assert.equal(risks(blank, true).length, 1);
  saved.failedName = { id: "x", value: "draft" };
  assert.equal(risks(saved, true).length, 1);
  assert.equal(risks(pending, true).length, 1);
  const before = risks(failed, true);
  assert.equal(before.length, 1);
  assert.equal(needsConfirmation(before, []), false);
  assert.equal(needsConfirmation(before, risks(failed, true)), false);
  assert.equal(needsConfirmation(before, risks({ ...failed, started: "b" }, true)), true);
  assert.equal(needsConfirmation(before, risks({ ...failed, pendingName: "draft" }, true)), true);
});

test("a switch invalidates a pending approval even when returning to the same ID", () => {
  const agent = observed("saved", { revision: 3 });
  agent.confirmName = { id: "x", value: "new" };
  assert.equal(saveView(agent, true).name, "name_confirm");
  assert.equal(risks(agent, true).length, 1);
  mergeSave(agent, observed("saved", { revision: 3 }));
  assert.ok(agent.confirmName);
  mergeSave(agent, observed("saved", { revision: 5 }));
  assert.equal(agent.confirmName, undefined);
  assert.deepEqual(risks(agent, true), []);
});

test("only a known target or an uninterrupted first prompt qualifies for automatic naming", () => {
  const agent = observed("saved", { revision: 2 });
  assert.equal(draftAction(agent), "confirm");
  agent.pendingBlank = 0;
  assert.equal(draftAction(agent), "confirm");
  agent.pendingBlank = 1;
  assert.equal(draftAction(agent), "check-age");
  agent.pendingTarget = "x";
  assert.equal(draftAction(agent), "apply");
  agent.pendingTarget = "y";
  assert.equal(draftAction(agent), "confirm");
});
