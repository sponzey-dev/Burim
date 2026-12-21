import test from "node:test";
import assert from "node:assert/strict";
import { createCodexStatus } from "./agent-state.js";
import { sideBySide } from "./work-review.js";

test("only explicit task records begin or finish a comparison",()=>{
  const events=[];
  const status=createCodexStatus(s=>events.push(s));
  for(const s of ["idle","working","working","blocked:kind=question:id=q","clear:id=q","working","done","done","working","error"])status.update("app=codex:state="+s);
  assert.deepEqual(events,["start","done","start","interrupted"]);
});
test("pairs edits, keeps empty sides and marks distinct change blocks",()=>{
  const lines=[{old:1,new:1},{old:2},{old:3},{new:2},{old:4,new:3},{new:4}];
  const rows=sideBySide(lines);
  assert.deepEqual(rows.filter(r=>r.first).map(r=>r.after?.new),[2,4]);
  assert.equal(rows[1].before.old,2);
  assert.equal(rows[2].after,undefined);
  assert.equal(rows[4].before,undefined);
});
