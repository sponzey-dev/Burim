import { test } from "node:test";
import assert from "node:assert/strict";
import { draftAction, saveView, risks, needsConfirmation, mergeSave, recoverCodex, recheckLink, restoreNameDraft, agentTitle, checkingLink, changedCodexChat } from "./conversation-save.js";

test("a blocked request survives an interrupted link but does not follow a switch", () => {
  const a = observed("saved", { revision: 3 });
  const cleared = observed("last", { revision: 4, previousRevision: 3, id: null });
  const back = observed("saved", { revision: 5, previousRevision: 3 });
  const b = observed("saved", { revision: 5, id: "b" });
  assert.equal(changedCodexChat(a, cleared), false);
  assert.equal(changedCodexChat(cleared, back), false);
  assert.equal(changedCodexChat(cleared, b), true);
  assert.equal(changedCodexChat(a, b), true);
});

test("a revoked link is only a previous title, then a verified return asks about its draft", () => {
  for (const title of [{ name: "Codex" }, { legacyName: "Burim" }]) {
    const a = observed("saved", { revision: 3 });
    a.conversation = { id: "x", ...title };
    a.pendingName = "draft";
    a.pendingTarget = "x";
    const label = title.name ?? title.legacyName;
    for (const state of ["checking", "last"]) {
      mergeSave(a, observed(state, { revision: 4, previousRevision: 3, id: null }));
      assert.equal(agentTitle(a, key => key), "agent_menu.save_" + state + " · " + label);
      assert.ok(checkingLink(a));
      assert.equal(a.pendingName, undefined);
      assert.equal(a.conversation, undefined);
      assert.equal(saveView(a, true).action, null);
      assert.deepEqual(risks(a, true).map(r => r.reason), ["save_" + state, "name_held"]);
    }
    const back = observed("saved", { revision: 5, previousRevision: 3 });
    back.conversation = { id: "x", ...title };
    mergeSave(a, back);
    assert.equal(agentTitle(a), label);
    assert.equal(a.confirmName.value, "draft");
    assert.equal(a.pendingName, undefined);
    assert.ok(!checkingLink(a));
  }
});

test("a clear cannot promote a historical name to a new chat or unverified revision", () => {
  const a = observed("saved", { revision: 3 });
  a.conversation = { id: "x", name: "A" };
  a.confirmName = { id: "x", value: "draft" };
  mergeSave(a, observed("last", { revision: 4, previousRevision: 3, id: null }));
  const b = observed("saved", { id: "y", revision: 5 });
  b.conversation = { id: "y", name: "B" };
  mergeSave(a, b);
  assert.equal(agentTitle(a), "B");
  assert.equal(saveView(a, true).name, null);
  assert.equal(risks(a, true)[0].reason, "name_held");
  assert.equal(a.confirmName, undefined);
  assert.equal(a.pendingName, undefined);
  mergeSave(a, observed("last", { revision: 8, previousRevision: 7, id: null }));
  assert.equal(agentTitle(a, key => key), "agent_menu.save_last");
});

test("a title lookup delay cannot discard a draft bound to the interrupted ID", () => {
  const a = observed("unknown", { revision: 7 });
  a.pendingTarget = "x";
  a.pendingName = "draft";
  mergeSave(a, observed("checking", { revision: 8, previousRevision: 7, id: null }));
  const back = observed("saved", { revision: 9, previousRevision: 7 });
  back.conversation = { id: "x", name: "original" };
  mergeSave(a, back);
  assert.deepEqual(a.confirmName, { id: "x", previous: "original", value: "draft" });
});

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

test("a fresh choice after clear can link the tab without running automatic recovery", () => {
  const agent = observed("last", { revision: 4, id: null, canAssign: true, manualOnly: true });
  assert.equal(saveView(agent, true).action, "find");
  agent.save.state = "unknown";
  agent.pendingName = "new name";
  assert.equal(recoverCodex(agent, () => assert.fail("no inference after clear"), true), undefined);
  const saved = observed("saved", { revision: 5, manual: true });
  saved.conversation = { id: "x", name: "original" };
  mergeSave(agent, saved);
  assert.equal(saveView(agent, true).action, null);
  assert.equal(draftAction(agent), "confirm");
  assert.equal(agent.pendingName, "new name");
});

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

test("an interrupted approval cannot disappear or overwrite a different chat", () => {
  for (const name of ["Codex","Claude Code"]) {
    const a = {...observed("saved", {revision:1}),name,writingName:{id:"x",value:"draft"}};
    mergeSave(a, observed("saved",{id:"y",revision:2}));
    assert.equal(a.heldName?.value,"draft");
    assert.equal(a.confirmName,undefined);
    delete a.writingName;
    const back=observed("saved",{revision:3});
    back.conversation={id:"x",name:"old"};
    mergeSave(a, back);
    assert.deepEqual(a.confirmName,{id:"x",previous:"old",value:"draft"});
  }
});

test("late originals need a recheck even with a known id, never for empty or failed tabs", async () => {
  for (const name of ["Codex","Claude Code"]) {
    const agent = {...observed("unknown",{revision:1}),name};
    let count = 0;
    const verify = async () => {count++;return false};
    await Promise.all([recheckLink(agent,verify),recheckLink(agent,verify)]);
    assert.equal(count,1);
    await recheckLink(agent,verify);
    assert.equal(count,1);
    await recheckLink(agent,verify,true);
    assert.equal(count,2);
    for (const state of ["pending","failed","saved","checking","last"]) {
      agent.save.state = state;
      await recheckLink(agent,verify,true);
    }
    assert.equal(count,2);
  }
});

test("Reload reconciles completed writes and only offers unresolved names on their own chat", () => {
  for (const name of ["Codex", "Claude Code"]) {
    const restored = (id, title) => {
      const a = { ...observed("saved", { id }), name, conversation: { id, name: title } };
      const tab = { nameDraft: { agent: name, id: "x", value: "초안" } };
      restoreNameDraft(tab, a);
      assert.equal(tab.nameDraft, undefined);
      assert.equal(agentTitle(a), title);
      assert.equal(a.pendingName, undefined);
      return a;
    };
    assert.deepEqual(risks(restored("x", "초안"), true), []);
    const chat = restored("y", "other");
    assert.equal(chat.confirmName, undefined);
    const back = restored("x", "original");
    mergeSave(chat, back);
    assert.deepEqual(chat.confirmName, { id: "x", previous: "original", value: "초안" });
    assert.equal(saveView(chat, true).name, "name_confirm");
    mergeSave(chat, { ...observed("saved", { id: "y" }), conversation: { id: "y" } });
    assert.equal(chat.heldName.value, "초안");
    assert.equal(chat.confirmName, undefined);
  }
});

test("record verification, ambiguous assignment and failed saves have distinct recovery actions", () => {
  const record = observed("unknown");
  const choose = observed("unknown", { id: null, canAssign: true });
  assert.deepEqual(saveView(record, true), { state: "record", action: "find", name: null });
  assert.deepEqual(saveView(choose, true), { state: "choose", action: "find", name: null });
  assert.equal(saveView(observed("pending"), true).action, null);
  assert.equal(saveView(observed("failed", {retry: "key"}), true).action, "retry");
  assert.equal(saveView(record, false).state, "unknown");
  restoreNameDraft({ codexDraft: "legacy" }, record);
  assert.equal(draftAction(record), "confirm");
  const claude = { ...observed("saved"), name: "Claude Code", pendingName: "new" };
  assert.equal(draftAction(claude), "confirm");
  claude.pendingTarget = "x";
  assert.equal(draftAction(claude), "check-age");
});

test("a record appearing after an unsuccessful manual check enables automatic recovery", async () => {
  const agent = { ...observed("unknown", { awaitingRecord: true }), name: "Claude Code" };
  let calls = 0;
  const verify = async () => ++calls === 2;
  assert.equal(await recheckLink(agent, verify, true), false);
  mergeSave(agent, observed("unknown", { awaitingRecord: false }));
  assert.equal(await recheckLink(agent, verify), true);
  assert.equal(calls, 2);
});
