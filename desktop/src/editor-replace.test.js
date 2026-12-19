import assert from "node:assert/strict";
import { test } from "node:test";
import { findMatches } from "./editor-find.js";
import { replacementEdit } from "./editor-replace.js";

test("plans a single ordinary replacement at the selected result", () => {
  const text = "foo Foo foo";
  const matches = findMatches(text, "foo");
  assert.deepEqual(replacementEdit(text, [matches[1]], "한글"), {
    start: 4, end: 7, text: "한글", count: 1,
  });
  assert.deepEqual(replacementEdit(text, [matches[1]], ""), {
    start: 4, end: 7, text: "", count: 1,
  });
  assert.equal(replacementEdit(text, [], "한글"), undefined);
  assert.equal(replacementEdit(text, [matches[0]], "foo"), undefined);
});

test("replaces the original snapshot only and preserves literal replacement data", () => {
  const text = "before foo Foo foo after";
  const matches = findMatches(text, "foo");
  assert.deepEqual(replacementEdit(text, matches, "foo_$&\\"), {
    start: 7, end: 18, text: "foo_$&\\ foo_$&\\ foo_$&\\", count: 3,
  });
  assert.deepEqual(replacementEdit(text, matches, "foo"), {
    start: 11, end: 14, text: "foo", count: 1,
  });
  assert.deepEqual(replacementEdit("aaaaa", findMatches("aaaaa", "aa"), "X"), {
    start: 0, end: 4, text: "XX", count: 2,
  });
});
