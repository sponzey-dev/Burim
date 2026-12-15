import test from "node:test";
import assert from "node:assert/strict";
import { advanceAgentState, inspectScreen } from "./agent-state.js";

const classify = (agent, lines) => inspectScreen(agent, lines).state;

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
