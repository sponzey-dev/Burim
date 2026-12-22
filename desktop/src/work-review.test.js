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

test("manual controls belong to the workspace even while its baseline is pending", async t => {
  const {createWorkReview} = await import("./work-review.js");
  const element = () => ({
    dataset: {}, classList: {add(){}}, setAttribute(key,value){this[key]=value;},
    append(){}, replaceChildren(){},
  });
  globalThis.document = {createElement:element, createElementNS:element};
  t.after(() => {delete globalThis.document;});
  const requests = [];
  let release;
  const pending = new Promise(resolve => {release=resolve;});
  const create = id => createWorkReview({id,recent:{},tree:{prepend(){}}},
    (_,request) => {requests.push(request); return pending;});
  const a=create("A"), b=create("B");
  const [start,review]=a.controls;
  assert.equal(review.disabled,true);
  start.onclick();
  assert.equal(start.disabled,true);
  assert.equal(start["aria-busy"],"true");
  assert.equal(b.controls[0].dataset.icon,"start");
  assert.equal(b.controls[1].disabled,true);
  release({});
  await new Promise(setImmediate);
  assert.equal(start.disabled,false);
  assert.equal(start.dataset.icon,"finish");
  assert.equal(review.disabled,false);
  a.signal({name:()=>"Codex"},"start");
  assert.equal(start.dataset.icon,"finish");
  await new Promise(setImmediate);
  assert.deepEqual(requests.map(r=>[r.id,r.action]),[["A","start"],["A","start"]]);
});
