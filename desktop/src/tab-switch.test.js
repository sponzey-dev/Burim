import test from "node:test";
import assert from "node:assert/strict";
import { tabSwitch, bindSwitchKeys, tabDetails } from "./tab-switch.js";

function sample() {
  const [a,b,c] = ["editor","terminal","viewer"].map(kind => ({kind, name: () => "same"}));
  const left = {items:[a,b]}, right = {items:[c]};
  const history = tabSwitch(() => [left,right].flatMap(workspace =>
    workspace.items.map(item => ({workspace,item}))));
  return {a,b,c,history,left,right};
}

test("switcher labels disambiguate duplicate names and show current tab state", () => {
  const {left,right,a,b} = sample();
  left.name = right.name = "api";
  left.path = "/a/api"; right.path = "/b/api";
  a.path = "lib/test.txt"; a.dirty = () => true;
  const label = (workspace,item) => tabDetails({workspace,item}, key => key);
  assert.equal(label(left,a).location, "/a/api/lib/test.txt");
  assert.notEqual(label(left,a).location,label(right,a).location);
  assert.equal(label(left,a).state, "editor.modified");
  b.number=3;
  b.agent = {name:"Codex", terminalId:4};
  b.terminalId = () => 4; b.running = () => true;
  b.agentStatus = {state:"blocked",reason:"approval",blocked:true};
  assert.match(label(left,b).state,/Codex.*ui.agent_approval/);
  assert.match(label(left,b).location,/3/);
  b.running = () => false;
  assert.doesNotMatch(label(left,b).state,/Codex/);
  assert.equal(label(left,{kind:"git",key:{path:"src/app.js"}}).location, "/a/api/src/app.js");
});

test("walk a fixed snapshot by identity, wrap, reverse and cancel without activation", () => {
  const {a,b,c,left,history:h} = sample();
  for (const item of [a,b,a,b,c,c]) h.visit(item);
  assert.equal(h.step(c,1).item,b);
  left.items.reverse();
  assert.equal(h.step(c,1).item,a);
  assert.equal(h.step(c,-1).item,b);
  assert.equal(h.step(c,-1).item,c);
  assert.equal(h.step(c,-1).item,a);
  h.cancel();
  assert.equal(h.finish(c), undefined);
  assert.deepEqual(h.step(c,1),{workspace:left,item:b});
  assert.equal(h.finish(c).item,b);
  assert.equal(h.finish(c),undefined);
  h.visit(b);
  assert.equal(h.step(b,1).item,c);
});

test("closed tabs cannot be replaced by new objects or activated on stale release", () => {
  const {a,b,c,left,right,history:h} = sample();
  assert.equal(h.step(c,1).item,a);
  left.items[0]={...a};
  assert.equal(h.finish(c),undefined);
  assert.equal(h.step(c,-1).item,b);
  h.forget(b);
  left.items.pop();
  assert.equal(h.finish(c),undefined);
  left.items=[];
  assert.equal(h.step(c,1), undefined);
  right.items=[];
  assert.equal(h.step(null,1),undefined);
});

test("only a deliberate Control release commits, never blur, Esc, IME or inactive contexts", () => {
  const host = new EventTarget();
  const calls = [];
  let enabled = true;
  const cancel = bindSwitchKeys(host, () => enabled, d => calls.push(d), () => calls.push("commit"), () => calls.push("cancel"));
  const key = (key, extra={}, type="keydown") => {
    const event = Object.assign(new Event(type, {cancelable:true}), {key,ctrlKey:true,...extra});
    host.dispatchEvent(event);
    return event.defaultPrevented;
  };
  assert.ok(!key("Tab",{ctrlKey:false}));
  assert.ok(!key("Tab",{isComposing:true}));
  assert.ok(!key("Tab",{metaKey:true}));
  enabled = false;
  assert.ok(!key("Tab"));
  enabled = true;
  assert.ok(key("Tab"));
  assert.ok(key("Tab",{shiftKey:true}));
  assert.ok(key("Escape"));
  const release = () => key("Control",{ctrlKey:false},"keyup");
  release();
  key("Tab"); host.dispatchEvent(new Event("blur")); release();
  key("Tab"); cancel(); release();
  key("Tab"); release(); release();
  assert.deepEqual(calls,[1,-1,"cancel",1,"cancel",1,"cancel",1,"commit"]);
});
