import test from "node:test";
import assert from "node:assert/strict";
import { classify } from "./agent-state.js";

test("the active composer supersedes quoted questions and previous prompts", () => {
  assert.equal(classify("Codex", ["› 1. Yes, proceed (y)", "2. No", "Press enter to confirm or esc to cancel"]), "input");
  assert.equal(classify("Codex", ["Would you like to run the following command?"]), "unknown");
  assert.equal(classify("Codex", ["› 1. Yes, proceed", "Esc to cancel", "› Ask Codex", "? for shortcuts"]), "idle");
  assert.equal(classify("Codex", ["◦ Working (2s • esc to interrupt)", "› Ask Codex", "? for shortcuts"]), "busy");
  assert.equal(classify("Codex", ["› esc to interrupt", "? for shortcuts"]), "idle");
  assert.equal(classify("Claude Code", ["❯ 1. Yes", "2. No", "Esc to cancel"]), "input");
  assert.equal(classify("Claude Code", ["Do you want to proceed?", "────", "❯", "────", "? for shortcuts"]), "idle");
  assert.equal(classify("Claude Code", ["────","❯","────","esc to interrupt"]), "busy");
  assert.equal(classify("Claude Code", ["Do you want to proceed?"]), "unknown");
  assert.equal(classify(undefined, ["────","❯","────","esc to interrupt"]), "unknown");
});
