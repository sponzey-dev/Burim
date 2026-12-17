import test from "node:test";
import assert from "node:assert/strict";
import { advanceAgentState, createCodexStatus, inspectScreen, agentEvents, nextWaitingAgent, terminalState } from "./agent-state.js";

const classify = (agent, lines) => inspectScreen(agent, lines).state;

test("Codex progress is independent of the visible screen and the selected terminal", () => {
  const inactive = createCodexStatus();
  const selected = createCodexStatus();
  inactive.update("state=working:app=codex");
  selected.update("state=idle:app=codex");
  const item = { agent: { name: "Codex" }, running: () => true, codexStatus: inactive };
  const working = advanceAgentState(undefined, terminalState(item), false);
  assert.equal(working.state, "working");
  assert.equal(selected.current().state, "idle");
  inactive.update("state=blocked:app=codex:kind=question:id=startup/hooks");
  assert.equal(terminalState(item).state, "blocked");
  inactive.update("state=clear:id=startup/hooks");
  assert.equal(terminalState(item).state, "working");
  inactive.update("state=done:app=claude");
  assert.equal(terminalState(item).state, "working");
  inactive.update("state=done:app=codex");
  assert.equal(advanceAgentState(working, terminalState(item), false).state, "done");
  inactive.update("state=clear");
  assert.equal(inactive.current(), undefined);
});

test("an uncertain repaint preserves the request identity, a resolved request ends it", () => {
  let previous;
  const step = (state) => {
    const next = advanceAgentState(previous, { state }, false);
    const active = agentEvents(next);
    const added = active.filter(kind => !agentEvents(previous).includes(kind));
    previous = next;
    return added;
  };
  assert.deepEqual(step("working"), []);
  assert.deepEqual(step("blocked"), ["blocked"]);
  assert.deepEqual(step("blocked"), []);
  assert.deepEqual(step("unknown"), []);
  assert.equal(previous.state, "unknown");
  assert.deepEqual(step("blocked"), []);
  assert.deepEqual(step("idle"), []);
  assert.deepEqual(step("blocked"), ["blocked"]);
  assert.deepEqual(agentEvents(undefined), []);
});

test("an unread completion survives an uncertain repaint and expires after viewing", () => {
  const working = advanceAgentState(undefined, { state: "working" }, false);
  const ready = advanceAgentState(working, { state: "idle" }, false);
  const finished = advanceAgentState(ready, { state: "idle", completed: true }, false);
  const repaint = advanceAgentState(finished, { state: "unknown" }, false);
  assert.deepEqual(agentEvents(finished), ["done"]);
  assert.deepEqual(agentEvents(repaint), ["done"]);
  assert.deepEqual(agentEvents(advanceAgentState(repaint, { state: "idle" }, true)), []);
});

test("waiting navigation excludes completions and unconfirmed requests and wraps", () => {
  const a = { agentStatus: { state: "blocked" } };
  const b = { agentStatus: { state: "blocked" } };
  const done = { agentStatus: { state: "done" } };
  const uncertain = { agentStatus: { state: "unknown", blocked: true } };
  assert.equal(nextWaitingAgent([a, done, uncertain, b], a), b);
  assert.equal(nextWaitingAgent([a, done, uncertain, b], b), a);
  assert.equal(nextWaitingAgent([a, done, uncertain, b], done), a);
  assert.equal(nextWaitingAgent([done, uncertain], done), undefined);
});

test("the active composer supersedes quoted questions and previous prompts", () => {
  assert.equal(classify("Codex", ["› 1. Yes, proceed (y)", "2. No", "Press enter to confirm or esc to cancel"]), "blocked");
  assert.equal(classify("Codex", ["Would you like to run the following command?"]), "unknown");
  assert.equal(classify("Codex", ["› 1. Yes, proceed", "Esc to cancel", "› Ask Codex", "? for shortcuts"]), "idle");
  assert.equal(classify("Codex", ["◦ Working (2s • esc to interrupt)", "› Ask Codex", "? for shortcuts"]), "working");
  assert.equal(classify("Codex", ["› esc to interrupt", "? for shortcuts"]), "idle");
  assert.equal(classify("Claude Code", ["❯ 1. Yes", "2. No", "Esc to cancel"]), "blocked");
  assert.equal(classify("Claude Code", ["Do you want to proceed?", "────", "❯", "────", "? for shortcuts"]), "idle");
  assert.equal(classify("Claude Code", ["────","❯","────","esc to interrupt"]), "working");
  assert.equal(classify("Claude Code", ["Do you want to proceed?"]), "unknown");
  assert.equal(classify(undefined, ["────","❯","────","esc to interrupt"]), "unknown");
});

test("normal completion is only unread for the observed live turn", () => {
  const codex = inspectScreen("Codex", ["› test", "• response", "Worked for 5s • 09:59", "› Ask Codex", "? for shortcuts"]);
  const claude = inspectScreen("Claude Code", ["❯ test", "⏺ response", "✻ Sautéed for 5s · done 9:59 AM", "● high · /effort", "────", "❯", "────"]);
  const working = advanceAgentState(undefined, { state: "working" }, false);
  const waiting = advanceAgentState(working, { state: "blocked" }, false);
  for (const complete of [codex, claude]) {
    assert.equal(complete.completed, true);
    assert.equal(advanceAgentState(undefined, complete, false).state, "idle");
    assert.equal(advanceAgentState(working, complete, true).state, "idle");
    const unread = advanceAgentState(working, complete, false);
    assert.equal(unread.state, "done");
    assert.equal(advanceAgentState(unread, complete, false).state, "done");
    assert.equal(advanceAgentState(unread, complete, true).state, "idle");
    assert.equal(advanceAgentState(waiting, complete, false).state, "idle");
    const readyBeforeMarker = advanceAgentState(working, { state: "idle" }, false);
    assert.equal(readyBeforeMarker.state, "idle");
    assert.equal(advanceAgentState(readyBeforeMarker, complete, false).state, "done");
  }
  const canceled = inspectScreen("Codex", ["Worked for 5s • 09:59", "› change", "✗ You canceled the request", "■ Conversation interrupted", "› Ask Codex", "? for shortcuts"]);
  assert.equal(canceled.completed, false);
  const aborted = advanceAgentState(working, canceled, false);
  assert.equal(aborted.state, "idle");
  assert.equal(advanceAgentState(aborted, codex, false).state, "idle");
});
