import { test } from "node:test";
import assert from "node:assert/strict";
import { undo, redo, undoDepth } from "@codemirror/commands";
import { codeState, replaceEdit } from "./editor-code.js";
import { replacementEdit } from "./editor-replace.js";
import { findMatches } from "./editor-find.js";

test("restore UTF-16 offsets and undo a replacement separately from the preceding input", () => {
  const original = "한글😀 abc\nabc";
  const view = {
    state: codeState(original, { selectionStart: 5, selectionEnd: 8 }),
    dispatch: tr => { view.state = tr.state ?? view.state.update(tr).state; },
  };
  assert.equal(view.state.sliceDoc(5, view.state.selection.main.to), "abc");
  view.dispatch({ changes: { from: original.length, insert: "한" }, userEvent: "input.type" });
  const text = view.state.sliceDoc();
  replaceEdit(view, replacementEdit(text, findMatches(text, "abc"), "다"));
  assert.equal(view.state.sliceDoc(), "한글😀 다\n다한");
  assert.equal(undoDepth(view.state), 2);
  assert.ok(undo(view));
  assert.equal(view.state.sliceDoc(), text);
  assert.ok(redo(view));
  assert.equal(view.state.sliceDoc(), "한글😀 다\n다한");
});

test("shorter replacement content clamps a restored selection without editing it", () => {
  const state = codeState("ab", {selectionStart: 3, selectionEnd: 9});
  assert.equal(state.selection.main.from, 2);
  assert.equal(state.selection.main.to, 2);
  assert.equal(undoDepth(state), 0);
});
