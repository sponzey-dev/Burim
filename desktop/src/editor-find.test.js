import assert from "node:assert/strict";
import { test } from "node:test";
import { findMatches, nextMatchIndex } from "./editor-find.js";

test("finds literal case-insensitive matches with textarea offsets", () => {
  assert.deepEqual(findMatches("😀 한글 한글", "한글"), [
    { start: 3, end: 5 }, { start: 6, end: 8 },
  ]);
  assert.deepEqual(findMatches("Foo foo FOOBAR", "foo"), [
    { start: 0, end: 3 }, { start: 4, end: 7 }, { start: 8, end: 11 },
  ]);
  assert.deepEqual(findMatches("a.b abb a*b [c]", "."), [{ start: 1, end: 2 }]);
  assert.deepEqual(findMatches("[c] [d]", "[c]"), [{ start: 0, end: 3 }]);
  assert.deepEqual(findMatches("김 김", " "), [{ start: 1, end: 2 }]);
  assert.deepEqual(findMatches("한글", ""), []);
  assert.deepEqual(findMatches("한글", "영문"), []);
});

test("wraps both directions while keeping zero results unselected", () => {
  assert.equal(nextMatchIndex(2, 3, 1), 0);
  assert.equal(nextMatchIndex(0, 3, -1), 2);
  assert.equal(nextMatchIndex(0, 1, -1), 0);
  assert.equal(nextMatchIndex(-1, 0, 1), -1);
});
