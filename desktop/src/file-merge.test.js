import test from "node:test";
import assert from "node:assert/strict";
import * as merge from "./file-merge.js";

test("align the two edits against the last accepted text", () => {
  const lines = Array.from({ length: 100 }, (_, i) => "line " + (i+1) + "\n");
  const base = lines.join("");
  const mine = base.replace("line 10\n", "내 변경\n");
  const disk = base.replace("line 80\n", "외부 변경\n");
  const parts = merge.compare(base, mine, disk);
  assert.deepEqual(parts.filter(p => p.changed).map(p => [p.left, p.right]), [[10,10],[80,80]]);
  assert.equal(parts.map(p => p.mine).join(""), mine);
  assert.equal(parts.map(p => p.disk).join(""), disk);
  const moved = merge.compare(base, "a\nb\n" + mine, disk.replace("line 18\n", ""));
  assert.deepEqual(moved.filter(p => p.changed).map(p => [p.left,p.right]), [[1,1],[12,10],[20,18],[82,79]]);
  assert.equal(moved[0].disk, "");
  assert.equal(moved.find(p => p.left === 20).disk, "");
  assert.equal(merge.compare(null, mine, disk), null);
  assert.equal(merge.compare(base, mine, "x\n".repeat(100000)), null);
});

test("merge only unambiguous groups, preserving exact text and line endings", () => {
  for (const [before, mine, disk, expected] of [
    ["a\nb\nc","A\nb\nc","a\nb\nC","A\nb\nC"],
    ["a\nb\nc","x\na\nb\nc","a\nb","x\na\nb"],
    ["a\nb","a\nx\nb","a\nx\nb","a\nx\nb"],
    ["a\nb","a\nx\nb","a\ny\nb",null],
    ["a\nb\nc","a\nc","a\nB\nc",null],
    ["a\nb\nc\nd\n","A\nB\nc\nd\n","a\nY\nZ\nd\n",null],
    ["a\n","a","a\nb\n",null],
    ["a\nb\n","b\n","b\n","b\n"],
    ["\n한글 \n\t\n끝","\n우리 \n\t\n끝","\r\n한글 \r\n\t\r\n마지막","\n우리 \n\t\n마지막"],
    ["","가\n","나\n",null],
    ["a\nb\nc\n","A\nb\nc\n","a\nB\nc\n","A\nB\nc\n"],
    ["a\nx\nx\nb\n","a\nx\nb\n","a\nX\nx\nb\n",null],
  ]) {
    const review = merge.createReview(before, mine, disk);
    assert.equal(review.result(), expected, JSON.stringify({before, mine, disk}));
    assert.equal(review.remaining(), expected == null ? 1 : 0);
  }
});

test("resolve three conflicts independently, including manual deletion and revision", () => {
  const review = merge.createReview("a\n1\nb\n2\nc\n3\nd","A\n1\nB\n2\nC\n3\nD","X\n1\nY\n2\nZ\n3\nd");
  const [first, second, third] = review.parts.filter(p => p.conflict);
  assert.equal(review.remaining(), 3);
  review.resolve(first, "mine");
  review.resolve(second, "disk");
  assert.equal(review.result(), null);
  review.resolve(third, "manual", "수정");
  assert.equal(review.result(), "A\n1\nY\n2\n수정\n3\nD");
  review.resolve(second, "mine");
  assert.equal(review.result(), "A\n1\nB\n2\n수정\n3\nD");
  review.resolve(first, "manual", "");
  assert.equal(review.result(), "1\nB\n2\n수정\n3\nD");
  assert.equal(first.mine,"A\n");
  assert.equal(first.disk,"X\n");
  const eof = merge.createReview("old", "mine", "disk");
  eof.resolve(eof.parts[0], "manual", "끝");
  assert.equal(eof.result(), "끝");
});
