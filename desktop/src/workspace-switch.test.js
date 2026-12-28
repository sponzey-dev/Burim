import assert from "node:assert/strict";
import test from "node:test";
import { matchWorkspaces, pendingConversations, pendingIndex } from "./workspace-switch.js";

function terminal(number, name, state, reason) {
  return {
    number, name: () => name, running: () => true, terminalId: () => number,
    agent: {name:"Codex", terminalId:number, conversation:{id:"chat-" + number}},
    agentStatus: {state, reason, unread:state === "done"},
  };
}

test("pending conversations span folded projects in sidebar order, with requests first", () => {
  const question = terminal(1,"결제 확인","blocked","question");
  const done = terminal(2,"답변","done");
  const approval = terminal(3,"결제 확인","blocked","approval");
  approval.agent.name = "Claude Code";
  const generic = terminal(4,"other","blocked");
  const a = {name:"api", path:"/a/api", items:[done,question,generic]};
  const b = {name:"api", path:"/b/api", items:[approval, terminal(5,"skip","working")],
    agentsCollapsed:true, searchPinned:true};
  const find = query => pendingConversations([a,b],query);
  assert.deepEqual(find("").matches.map(m => [m.workspace.path,m.item.number,m.status]), [
    [a.path,1,"question"], [a.path,4,"blocked"], [b.path,3,"approval"], [a.path,2,"unread"],
  ]);
  assert.deepEqual(find("결제".normalize("NFD")).matches.map(m => m.item),[question,approval]);
  assert.equal(find(" API ").matches.length,4);
  assert.equal(find(" /B/ ").matches[0].item,approval);
  assert.equal(find("claUde").matches[0].item,approval);
  assert.deepEqual(find("skip"),{total:4,matches:[]});
  assert.deepEqual(pendingConversations([b,a],"").matches.map(m => m.item),[approval,question,generic,done]);
});

test("failed and empty reviews stay distinct from completions without a comparison", () => {
  const items = [1,2,3].map(n => terminal(n,"same","done"));
  items[2].agent.name = "Claude Code";
  const runs = [{key:1,error:true}, {key:2,data:{files:[]}}];
  const review = {completed: item => runs[items.indexOf(item)]};
  const w = {name:"api",path:"/a/api",items,review};
  assert.deepEqual(pendingConversations([w],"").matches.map(row => row.review),[
    {key:1,state:"failed",count:undefined}, {key:2,state:"empty",count:0}, undefined,
  ]);
});

test("only live requests and unread results counted by the sidebar appear", () => {
  const ended = terminal(1,"ended","done");
  ended.running = () => false;
  const uncertain = terminal(2,"unknown","unknown");
  uncertain.agentStatus.blocked = true;
  const w = {name:"test", path:"/test", items:[{},ended,uncertain,terminal(3,"idle","idle")]};
  assert.deepEqual(pendingConversations([w],""), {total:0,matches:[]});
  uncertain.agentStatus.unread = true;
  assert.equal(pendingConversations([w],"").matches[0].status,"unread");
});

test("match one row per open project by normalized name or path, including empty workspaces", () => {
  const a = {name:"api", path:"/a/api", items:[{},{}]};
  const b = {name:"api", path:"/b/api", items:[]};
  const c = {name:"한글", path:"/user/한글".normalize("NFD")};
  const open = [a,b,c];
  assert.deepEqual(matchWorkspaces(open, " API "), [a,b]);
  assert.deepEqual(matchWorkspaces(open, "/B/a"), [b]);
  assert.deepEqual(matchWorkspaces(open, "한글".normalize("NFD")), [c]);
  assert.deepEqual(matchWorkspaces(open, "/user/한"), [c]);
  assert.deepEqual(matchWorkspaces(open, "other"), []);
  assert.deepEqual(matchWorkspaces([a,c], "/B/a"), []);
});

test("live refresh follows the selected request, never the same name or index", () => {
  const item = terminal(1,"same","blocked","question");
  const w = {name:"api", path:"/a/api", items:[item]};
  const rows = () => pendingConversations([w],"").matches;
  const first = rows()[0];
  w.items.unshift(terminal(2,"same","blocked","question"));
  assert.equal(pendingIndex(rows(), first),1);
  item.agentStatus.request = "new";
  assert.equal(pendingIndex(rows(), first),-1);
  const next = rows()[1];
  item.agent.conversation.id = "replacement";
  assert.equal(pendingIndex(rows(), next),-1);
  const reused = rows()[1];
  item.agent = {...item.agent};
  assert.equal(pendingIndex(rows(), reused),-1);
  const ended = rows()[1];
  w.items.pop();
  assert.equal(pendingIndex(rows(), ended),-1);
  assert.equal(pendingIndex(rows(), undefined),-1);
});

test("pin group first, then last actual visit, ties follow sidebar without moving it", () => {
  const open = ["a","b","c","d","e"].map(name => ({name, path:"/"+name}));
  const [a,b,c,d,e] = open;
  b.searchPinned = d.searchPinned = true;
  c.lastVisit = 4;
  d.lastVisit = 2;
  assert.deepEqual(matchWorkspaces(open, ""), [d,b,c,a,e]);
  b.searchPinned = false;
  assert.deepEqual(matchWorkspaces(open, ""), [d,c,a,b,e]);
  assert.deepEqual(open, [a,b,c,d,e]);
});

test("only pending requests sort by first observation with stable ties", () => {
  const a = terminal(1,"a","blocked","question");
  const b = terminal(2,"b","blocked","approval");
  const c = terminal(3,"c","blocked");
  const done = terminal(4,"d","done");
  const work = [{name:"api",path:"/a/api",items:[done,a,c]},{name:"api",path:"/b/api",items:[b]}];
  a.agentStatus.waitSince = 10;
  b.agentStatus.waitSince = 2;
  c.agentStatus.waitSince = 10;
  const entries = () => pendingConversations(work,"").matches;
  assert.deepEqual(entries().map(e=>e.item),[b,a,c,done]);
  const selected = entries()[0];
  b.agentStatus.waitSince = 100;
  assert.equal(pendingIndex(entries(),selected),-1);
});
