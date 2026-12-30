import test from "node:test";
import assert from "node:assert/strict";
import { createCodexStatus } from "./agent-state.js";
import { sideBySide } from "./work-review.js";
import { pendingConversations, pendingIndex } from "./workspace-switch.js";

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

async function fixture(t, invoke, show) {
  const {createWorkReview}=await import("./work-review.js");
  const element=()=>({
    dataset:{},classList:{add(){}},setAttribute(k,v){this[k]=v;},
    children:[], append(...els){this.children.push(...els);},replaceChildren(...els){this.children=els;},
    add(option){if(option.selected)this.value=option.value;},
  });
  globalThis.document={createElement:element,createElementNS:element};
  globalThis.Option=class {constructor(label,value){this.value=value;}};
  t.after(()=>{delete globalThis.document;delete globalThis.Option;});
  const terminal=id=>({name:()=>"same",running:()=>true,terminalId:()=>id,agentObserved:true,
    agent:{terminalId:id,name:"Codex",conversation:{id:"chat"+id}}});
  const a=terminal(1),b=terminal(2);
  const review=createWorkReview({id:"workspace",recent:{},items:[a,b]},invoke,show);
  return {review,a,b};
}
const settle=()=>new Promise(setImmediate);

test("pending rows bind overlapping results to the original workspace and turn",async t=>{
  const late=Promise.withResolvers();
  const left=await fixture(t,(_, {key,action})=>key===2 && action==="finish"
    ? late.promise : {files:[{}, {}, {}]});
  const right=await fixture(t,()=>({files:[],partial:true}));
  const projects=[left,right].map(({a,b,review},i)=>{
    for (const item of [a,b]) item.agentStatus={state:"done",unread:true};
    return {name:"api",path:i?"/b/api":"/a/api",items:[a,b],review};
  });
  const rows=()=>pendingConversations(projects,"api").matches;
  const {a,b,review}=left;
  review.signal(a,"start");
  right.review.signal(right.a,"start");
  review.signal(b,"start");
  await settle();
  review.signal(b,"done");
  review.controls[0].onclick();
  review.signal(a,"done");
  right.review.signal(right.a,"done");
  await settle();
  const before=rows();
  assert.deepEqual(before.map(r=>r.review),[
    {key:1,state:"ready",count:3}, {key:2,state:"loading",count:undefined},
    {key:1,state:"partial",count:0}, undefined,
  ]);
  late.resolve({files:[{}]});await settle();
  assert.deepEqual(rows()[1].review,{key:2,state:"ready",count:1});
  assert.equal(pendingIndex(rows(),before[1]),1);
  review.signal(a,"start");await settle();review.signal(a,"done");await settle();
  assert.equal(pendingIndex(rows(),before[0]),-1);
  right.review.invalidate(right.a);
  assert.equal(pendingIndex(rows(),before[2]),-1);
  assert.equal(rows()[2].review,undefined);
  b.agentStatus={state:"blocked",reason:"approval"};
  assert.equal(rows()[0].review,undefined);
  a.agentStatus.unread=false;
  assert.ok(!rows().some(r=>r.item===a));
  assert.ok(review.completed(a));
});

test("overlapping same-name turns keep their own snapshots across manual start and late finish",async t=>{
  const disk=[],baseline=new Map(),calls=[];
  const late=Promise.withResolvers();
  const {review,a,b}=await fixture(t,async(_,{id,key,action})=>{
    calls.push([id,key,action]);
    if(action==="start")baseline.set(key,disk.length);
    const files=disk.slice(baseline.get(key));
    if(key===2 && action==="finish")await late.promise;
    return {files};
  });
  review.signal(a,"start");await settle();disk.push("a");
  review.signal(b,"start");await settle();disk.push("b");
  review.signal(b,"done");review.signal(b,"done");await settle();disk.push("c");
  review.signal(a,"done");review.controls[0].onclick();await settle();
  assert.equal(review.completed(b).pending,true);
  assert.equal(review.completed(a).key,1);
  assert.deepEqual(review.completed(a).data.files,["a","b","c"]);
  late.resolve();await settle();
  assert.equal(review.completed(b).key,2);
  assert.deepEqual(review.completed(b).data.files,["b"]);
  assert.deepEqual(calls,[[1,"start"],[2,"start"],[2,"finish"],[1,"finish"],[3,"start"]].map(c=>["workspace",...c]));
});

test("missing signals, newer turns, replaced agents, chat switches and expiry cannot reuse a result",async t=>{
  const late=Promise.withResolvers();
  const {review,a,b}=await fixture(t,(_,{key,action})=>key===1&&action==="finish"?late.promise:{files:[]});
  const turn=async(item,end="done")=>{review.signal(item,"start");await settle();review.signal(item,end);await settle();};
  review.signal(a,"done");
  assert.equal(review.completed(a),undefined);
  await turn(a);
  review.signal(a,"start");late.resolve({files:[]});await settle();
  assert.equal(review.completed(a),undefined);
  review.signal(a,"interrupted");await settle();
  assert.equal(review.completed(a),undefined);
  await turn(a);
  a.agent={...a.agent};
  assert.equal(review.completed(a),undefined);
  await turn(a);
  a.agent.conversation.id="other";
  assert.equal(review.completed(a),undefined);
  await turn(a);
  review.invalidate(a);
  assert.equal(review.completed(a),undefined);
  await turn(a);
  for(let i=0;i<8;i++)await turn(b);
  assert.equal(review.completed(a),undefined);
  assert.ok(review.completed(b));
  review.dispose();
  assert.equal(review.completed(b),undefined);
});

test("open the requested turn directly, never fall back or acknowledge the terminal",async t=>{
  const shown=[];
  const {review,a,b}=await fixture(t,()=>({files:[]}),tab=>shown.push(tab));
  for(const item of [a,b]){
    item.agentStatus={state:"done",unread:true};
    review.signal(item,"start");await settle();review.signal(item,"done");await settle();
  }
  a.name=()=>"renamed";
  review.openCompleted(a,1);
  assert.equal(shown[0].panel.children[0].children[0].value,"1");
  review.openCompleted(b,2);
  assert.equal(shown[0],shown[1]);
  assert.equal(shown[1].panel.children[0].children[0].value,"2");
  review.signal(a,"start");
  review.openCompleted(a,1);
  review.openCompleted(b,1);
  assert.equal(shown.length,2);
  assert.ok(a.agentStatus.unread && b.agentStatus.unread);
});

test("pending, failed and partial snapshots are distinct from zero changes",async()=>{
  const {reviewSummary}=await import("./work-review.js");
  const empty={data:{files:[]}};
  assert.deepEqual(reviewSummary({...empty,pending:true}),{state:"loading"});
  assert.deepEqual(reviewSummary({...empty,error:true}),{state:"failed"});
  assert.deepEqual(reviewSummary(empty),{state:"empty",count:0,plus:0,minus:0});
  assert.equal(reviewSummary({...empty,gap:true}).state,"partial");
  assert.deepEqual(reviewSummary({data:{partial:true,files:[
    {diff:{},plus:12,minus:4},{diff:{},plus:6,minus:0},{diff:null}
  ]}}),{state:"partial",count:3,plus:18,minus:4});
});

test("file participation is scoped to a conversation, never the interval title", async () => {
  const { participation } = await import("./work-review.js");
  const first={agent:"Codex", name:"api", number:1};
  const second={agent:"Codex", name:"api", number:2};
  assert.equal(participation({}).key,"review.unknown");
  assert.equal(participation({participants:[first]}).label,"Codex");
  const both=participation({participants:[first,second]});
  assert.equal(both.key,"review.shared");
  assert.equal(both.details.length,2);
  assert.notEqual(...both.details);
  assert.ok(both.details.every(text=>text.includes("api") && text.includes("Codex")));
});
