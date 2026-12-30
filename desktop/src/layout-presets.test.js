import test from 'node:test';
import assert from 'node:assert/strict';
import {capture, arrange, guard} from './layout-presets.js';
import {leaves} from './split-layout.js';

const pane = (...items) => ({items,active:items[0]});
const file = path => ({kind:'editor',path,target:'/a/'+path,dirty:()=>true});
const shell = id => ({kind:'terminal',number:1,terminalId:()=>id});
function project(first,second) {
  const root=second?{axis:'x',ratio:0.36,first,second}:first;
  return {path:'/a',items:leaves(root).flatMap(p=>p.items),layout:{root,focus:first}};
}
const catalog={files:{a:'a',b:'b',c:'c'},chats:{}};
test('capture saves geometry and references only and rejects a stale response',()=>{
  const a=file('a'), b=shell(1);
  a.text='secret';
  const w=project(pane(a),pane(b)),valid=guard(w);
  const tree=capture(w,catalog);
  assert.equal(tree.ratio,0.36);
  assert.doesNotMatch(JSON.stringify(tree), /secret|terminal|number|dirty/);
  assert.ok(valid());
  b.terminalId=()=>2;
  assert.ok(!valid());
});
test('partial matches keep extra tabs, current input and pins without reopening missing tabs',()=>{
  const a=file('a'),b=file('b'),c=file('c'),extra=file('new');
  const tree=capture(project(pane(a,b),pane(c)),catalog);
  b.pinned=true;
  const current=project(pane(extra,a,b));
  const result=arrange(current,tree,catalog);
  assert.deepEqual(result.counts,{placed:2,skipped:1,kept:1});
  assert.deepEqual(result.root.items,[b,a,extra]);
  assert.equal(result.focus.active,extra);
  assert.deepEqual(current.layout.root.items,[extra,a,b]);
  const other=project(pane(a),pane(extra,b,c));
  const split=arrange(other,tree,catalog);
  assert.ok(split.root.second.items.includes(extra));
  assert.equal(split.root.first.active,a);
  assert.equal(split.root.ratio,0.36);
});
test('only continuing shells and comparison tabs match, even after reusing a terminal number',()=>{
  const a=file('a'),b=shell(1),git={kind:'git'},review={kind:'review'};
  const tree=capture(project(pane(a),pane(b,git,review)),catalog);
  const w=project(pane(b,git,a,review));
  assert.deepEqual(arrange(w,tree,catalog).root.second.items,[b,git,review]);
  b.terminalId=()=>3;
  const reloaded=project(pane(file('a'),b,{kind:'git'},shell(1)));
  assert.deepEqual(arrange(reloaded,tree,catalog).counts,{placed:1,skipped:3,kept:3});
});
test('confirmed conversations follow exact identity across relaunch, never an ambiguous match',()=>{
  const chat={kind:'chat',agent:'codex',cwd:'',id:'X'};
  const y={...chat,id:'Y',agent:'claude'};
  const tree=capture(project(pane(shell(1)),pane(shell(2))),{chats:{1:chat,2:y}});
  const x2=shell(7),y2=shell(8);
  const w=project(pane(y2,x2));
  const result=arrange(w,tree,{chats:{7:chat,8:y}});
  assert.equal(result.root.first.active,x2);
  assert.equal(result.focus.active,y2);
  assert.throws(()=>arrange(w,tree,{chats:{7:y,8:y}}),{key:'preset.none'});
  assert.throws(()=>arrange(w,tree,{chats:{7:{...chat,cwd:'other'}}}),{key:'preset.none'});
});
test('keep intentional empty panes and reject invalid, missing or retargeted references',()=>{
  const a=file('a'), w=project(pane(a),pane());
  const tree=capture(w,catalog);
  assert.deepEqual(arrange(w,tree,catalog).root.second.items,[]);
  for(const bad of [{...tree,ratio:0},{...tree,second:tree.first}])
    assert.throws(()=>arrange(w,bad,catalog),{key:'preset.invalid'});
  assert.throws(()=>arrange(w,tree,{files:{a:'b'}}),{key:'preset.none'});
});

test("an unavailable conversation does not take the place of a continuing shell",()=>{
  const old=shell(42),doc=file('b');
  const w=project(pane(doc),pane(old));
  const saved=capture(w,catalog);
  const valid=guard(w);
  old.agent={pid:9,started:'now',conversation:{id:'new'}};
  assert.equal(valid(),false);
  assert.deepEqual(arrange(w,saved,catalog).counts,{placed:1,skipped:1,kept:1});
  const pending=guard(w);
  w.layout.root.ratio=0.42;
  assert.equal(pending(),false);
});

test("collapsing a missing split keeps the focused new tab and all existing tabs exactly once",()=>{
  const a=file("a"),b=file("b"),other=file("missing");
  const tree=capture(project(pane(a),pane(b)),catalog);
  const extra=project(pane(a),pane(other));
  extra.layout.focus=extra.layout.root.second;
  const result=arrange(extra,tree,catalog);
  assert.deepEqual(result.root.items,[a,other]);
  assert.equal(result.focus.active,other);
  assert.deepEqual(result.counts,{placed:1,skipped:1,kept:1});
});
