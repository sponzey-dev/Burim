import test from "node:test";
import assert from "node:assert/strict";
import { compactLabel, agentLabels } from "./sidebar-labels.js";

const chars = new Intl.Segmenter(undefined, {granularity:"grapheme"});
const fit = width => text => Array.from(chars.segment(text)).length <= width;
const show = (names, width) => names.map(name => compactLabel(name, names, fit(width)));

test("shared project prefix yields to the distinctive part and returns at full width", () => {
  const names = ["Sponzey Burim", "Sponzey Desk"];
  assert.deepEqual(show(names,6), ["…Burim", "…Desk"]);
  assert.deepEqual(show(names,2), ["…B", "…D"]);
  assert.deepEqual(show(names,20), names);
  assert.deepEqual(show(["Sponzey Burim"],6), ["Sponz…"]);
  assert.deepEqual(show(["api","api"],4), ["api","api"]);
});

test("a difference in the middle survives a common ending", () => {
  const names = ["결제 오류 확인 내역","결제 오류 수정 내역"];
  const [first,second] = show(names,4);
  assert.equal(first,"…확인…");
  assert.equal(second,"…수정…");
});

test("matching suffixes in different families keep their identifying prefix", () => {
  const names = ["North API", "North Web", "South API", "South Web"];
  assert.equal(new Set(show(names, 6)).size, 4);
});

test("same agent and conversation use the terminal number without changing the source", () => {
  const rows = ["확인","수정","수정"].map((end,i)=>({name:"Codex · 결제 오류 "+end, number:i+1}));
  const labels = agentLabels(rows);
  assert.deepEqual(labels, ["Codex · 결제 오류 확인","Codex · 결제 오류 수정 #2","Codex · 결제 오류 수정 #3"]);
  assert.equal(new Set(show(labels,5)).size,3);
  assert.deepEqual(agentLabels(rows.slice(0,2)),["Codex · 결제 오류 확인","Codex · 결제 오류 수정"]);
});

test("never split a combined character or exceed the supplied width", () => {
  for (const end of ["가","👨‍👩‍👧","e\u0301"]) {
    const names = ["App "+end, "App B"];
    assert.equal(show(names,2)[0], "…"+end);
    assert.equal(show(names,1)[0], "…");
    assert.equal(show(names,0)[0], "");
  }
});
