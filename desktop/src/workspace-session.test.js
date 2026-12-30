import assert from "node:assert/strict";
import { test } from "node:test";
import { layout, put, show, move, leaves } from "./split-layout.js";
import { captureWorkspaces, reloadSession, restoreWorkspaces } from "./workspace-session.js";

test("workspace search pins restore independently of folding, visits and tab pins", async () => {
  const a = {path:"/a/api", items:[], agentsCollapsed:true, lastVisit:7};
  const b = {path:"/b/api", items:[], searchPinned:true};
  const session = captureWorkspaces([b,a],a);
  assert.equal(session.workspaces[0].searchPinned, true);
  assert.ok(!("searchPinned" in session.workspaces[1]));
  assert.ok(!("lastVisit" in session.workspaces[1]));
  session.workspaces.push({path:"/bad",tabs:[],searchPinned:"true"});
  const restored = [];
  await restoreWorkspaces(session, path => ({path}), null,
    w => restored.push([w.path, w.searchPinned, w.agentsCollapsed]), assert.fail);
  assert.deepEqual(restored, [[b.path,true,false],[a.path,false,true],["/bad",false,false]]);
});

test("folding follows the folder path across reorder and tolerates legacy or malformed flags", async () => {
  const a = {path:"/a/api", items:[]}, b = {path:"/b/api", items:[], agentsCollapsed:true};
  const session = captureWorkspaces([b,a],a);
  assert.equal(session.workspaces[0].agentsCollapsed, true);
  assert.ok(!("agentsCollapsed" in session.workspaces[1]));
  session.workspaces.push({path:"/c",tabs:[],agentsCollapsed:"true"});
  const restored = [];
  await restoreWorkspaces(session, path => ({path}), null,
    w => restored.push([w.path, Boolean(w.agentsCollapsed)]), assert.fail);
  assert.deepEqual(restored, [[b.path,true],[a.path,false],["/c",false]]);
});

test("unresolved Codex names survive normal quit separately from shell names", () => {
  const item = { kind: "terminal", number: 1, customName: "shell",
    agent: { name: "Codex", pendingName: "작업 초안" } };
  const folder = {path: "/a", items: [item], active: item};
  const capture = () => captureWorkspaces([folder], folder).workspaces[0].tabs[0];
  assert.equal(capture().codexDraft, "작업 초안");
  assert.equal(capture().name, "shell");
  item.agent = {name: "Codex", confirmName: { value: "awaiting" }};
  assert.equal(capture().codexDraft, "awaiting");
  item.agent = {name: "Claude Code", pendingName: "other"};
  assert.equal(capture().codexDraft, undefined);
});

test("records actual workspace order and only persisted tabs", () => {
  const terminal = { kind: "terminal", number: 3 };
  const editor = { kind: "editor", path: "README.md" };
  const second = { path: "/b/api", items: [] };
  const first = { path: "/a/api", items: [terminal, { kind: "utility" }, editor], active: editor };
  assert.deepEqual(captureWorkspaces([first, second], second), {
    version: 1, selected: second.path, recovered: [], workspaces: [
      { path: first.path, active: 1, tabs: [terminal, editor] },
      { path: second.path, active: null, tabs: [] },
    ],
  });
});

test("restores in order, skips an unavailable workspace and de-duplicates folders", async () => {
  const folders = [];
  const items = [];
  const failures = [];
  const opened = await restoreWorkspaces({ selected: "/missing/api", workspaces: [
    { path: "/missing/api", active: 0, tabs: [{ kind: "terminal", number: 1 }] },
    { path: "/a/api", active: 1, tabs: [{ kind: "editor", path: "missing" }, { kind: "terminal", number: 3 }] },
    { path: "/a/api", active: null, tabs: [] },
    { path: "/b/api", active: null, tabs: [] },
  ] }, async path => {
    if (path.startsWith("/missing")) throw new Error("missing folder");
    const folder = { path };
    folders.push(folder);
    return folder;
  }, async (_, tab) => {
    if (tab.path === "missing") throw new Error("missing file");
    return tab;
  }, (folder, item) => items.push([folder.path, item?.number]), path => failures.push(path));

  assert.deepEqual(folders.map(f => f.path), ["/a/api", "/b/api"]);
  assert.deepEqual(items, [["/a/api", 3], ["/b/api", undefined]]);
  assert.deepEqual(failures, ["/missing/api", "/a/api/missing"]);
  assert.equal(opened, folders[0]);
});

test("captures and restores names in the workspace that owns each terminal", async () => {
  const a = { path: "/a/api", items: [
    { kind: "terminal", number: 1, customName: "결제 오류", terminalId: () => 21 },
    { kind: "terminal", number: 2 },
  ] };
  const b = { path: "/b/api", items: [{ kind: "terminal", number: 1, customName: "Review" }] };
  a.active = a.items[0];
  b.active = b.items[0];
  const session = captureWorkspaces([a, b], b);
  assert.deepEqual(session.workspaces[0].tabs, [
    { kind: "terminal", number: 1, terminal: 21, name: "결제 오류" },
    { kind: "terminal", number: 2 },
  ]);
  const restored = [];
  await restoreWorkspaces(session, async path => ({ path }), async (_, tab) => tab,
    (workspace, active) => restored.push([workspace.path, active.number, active.name]), assert.fail);
  assert.deepEqual(restored, [["/a/api", 1, "결제 오류"], ["/b/api", 1, "Review"]]);
});

test("keeps only explicitly retained drafts and surfaces a draft whose file cannot reopen", async () => {
  const draft = { text: "draft", base: "original", selectionStart: 2, selectionEnd: 3 };
  const file = { kind: "editor", path: "README.md", draft: () => draft };
  const discarded = { kind: "editor", path: "other.md", draft: () => assert.fail("discarded draft read") };
  const workspace = { path: "/a/api", items: [file, discarded], active: file };
  const session = captureWorkspaces([workspace], workspace, new Set([file]));
  assert.equal(session.workspaces[0].tabs[0].draft, draft);
  assert.equal(session.workspaces[0].tabs[1].draft, undefined);
  const recovery = [];
  await restoreWorkspaces(session, async path => ({ path }), async () => { throw Error("missing"); },
    () => {}, (_path, _error, drafts) => recovery.push(...drafts));
  assert.deepEqual(recovery, [{ path: "/a/api/README.md", draft }]);
});

function splitSession() {
  const [a,b,c] = ["/a/api","/b/api","/c"].map(path => ({path, layout:layout(), items:[]}));
  const board = {};
  show(board,a);
  show(board,b,"right");
  show(board,a);
  show(board,c);
  show(board,b);
  board.root.ratio = 0.46;
  a.items.push({kind:"terminal",number:1},{kind:"editor",path:"a.md"},{kind:"terminal",number:2});
  for (const item of a.items) put(a.layout,item);
  move(a.layout,a.items[1],a.layout.focus,"top");
  a.layout.root.ratio = .37;
  a.active = a.layout.focus.active;
  return captureWorkspaces([a,b,c],b,new Set(),[],board);
}

async function reopen(session, missing) {
  const board = {}, all = [], errors = [];
  const current = await restoreWorkspaces(session, path => {
    if (path === missing) throw Error("missing");
    const w = {path, layout:layout()};
    all.push(w);
    return w;
  }, (w,item) => {
    if (missing && item.path === missing) throw Error("missing");
    put(w.layout,item);
    return item;
  }, (w,item) => { if (item) put(w.layout,item); }, path => errors.push(path),board);
  return {board,all,current,errors};
}

test("split session retains hidden groups, focus and stable membership after shell exit",async () => {
  const session = splitSession();
  session.workspaces[0].tabs.shift();
  const {board,all:[a,b,c],current} = await reopen(session);
  assert.equal(board.root?.ratio,.46);
  assert.deepEqual(leaves(board.root).map(s => s.workspace),[c,b]);
  assert.equal(board.focus.workspace,current);
  assert.equal(a.layout.root.ratio,.37);
  assert.equal(a.layout.focus.active.path,"a.md");
  assert.deepEqual(a.layout.root.second.items.map(i=>i.number),[2]);
});

test("missing references collapse locally and malformed trees keep the flat tabs",async () => {
  const session = splitSession();
  const partial = await reopen(session,"a.md");
  assert.deepEqual(partial.errors,["/a/api/a.md"]);
  assert.deepEqual(partial.all[0].layout.root.items.map(i=>i.number),[1,2]);
  const result = await reopen(session,"/b/api");
  assert.equal(result.current.path,"/c");
  assert.equal(result.board.root.workspace,result.current);
  for (const bad of [{ratio:2},{ratio:"0.5"},{axis:"z"},{second:{items:["editor:/other"]}},
    {second:session.workspaces[0].layout.first}]) {
    const invalid = structuredClone(session);
    Object.assign(invalid.workspaces[0].layout,bad);
    invalid.layout.second = invalid.layout.first;
    const {all:[a],board,current} = await reopen(invalid);
    assert.equal(a.layout.root.items.length,3);
    assert.equal(board.root.workspace,current);
  }
});

test("a deliberately empty focused split survives without spawning a terminal", async () => {
  const shell = {kind:"terminal", number:4};
  const a = {path:"/a/api", items:[shell], layout:layout()};
  put(a.layout, shell);
  move(a.layout, shell, a.layout.focus, "right");
  const session = captureWorkspaces([a], a);
  const {board, current} = await reopen(session);
  assert.equal(board.root.workspace, current);
  assert.equal(current.layout.focus, current.layout.root.second);
  assert.deepEqual(current.layout.focus.items, []);
  assert.equal(current.layout.root.first.active.number, 4);
});

test("legacy sessions keep one pane and the selected tab", async () => {
  const tabs = [{kind:"terminal", number:2}, {kind:"editor", path:"notes"}];
  const {current,board} = await reopen({selected:"/b",workspaces:[
    {path:"/a",tabs:[]},{path:"/b",active:0,tabs},
  ]});
  assert.equal(board.root.workspace,current);
  assert.equal(current.layout.focus.active, tabs[0]);
  assert.deepEqual(current.layout.root.items,tabs);
});

test("a preview restores as a file reference without binary data or a draft",()=>{
  const item={kind:"viewer",path:"a.pdf"};
  const w={path:"/api",items:[item],active:item};
  assert.deepEqual(captureWorkspaces([w],w).workspaces[0].tabs,[{kind:"editor",path:"a.pdf"}]);
});

test("pin keys in a saved pane cannot shift onto neighbors after a missing file or shell", async () => {
  const w = {path:"/one",layout:layout(),items:[
    {kind:"terminal",number:1,pinned:true},
    {kind:"editor",path:"missing.txt",pinned:true},
    {kind:"viewer",path:"img.png",pinned:true},
    {kind:"terminal",number:2},
    {kind:"editor",path:"other.txt"},
  ]};
  for (const item of w.items) put(w.layout,item);
  const session = captureWorkspaces([w],w);
  session.workspaces[0].tabs.shift();
  const {current} = await reopen(session,"missing.txt");
  assert.deepEqual(current.layout.focus.items.map(tab => !!tab.pinned),[true,false,false]);
  assert.equal(current.layout.focus.active.path,"other.txt");
  delete session.workspaces[0].layout.pinned;
  const legacy = await reopen(structuredClone(session),"missing.txt");
  assert.equal(legacy.current.layout.focus.items.some(i=>i.pinned),false);
});

test("reordering tabs preserves the active session, pin groups and order on restore", async () => {
  const { reorderTab } = await import("./split-layout.js");
  const w = {path:"/tabs",layout:layout(),items:[
    {kind:"terminal",number:1,pinned:true}, {kind:"editor",path:"pin.md",pinned:true},
    {kind:"editor",path:"a.md"}, {kind:"terminal",number:2}, {kind:"viewer",path:"b.png"},
  ]};
  const [p,q,a,b,c] = w.items;
  for (const item of w.items) put(w.layout,item);
  put(w.layout,b);
  const pane = w.layout.focus;
  w.active = pane.active;
  assert.ok(reorderTab(pane,a,c));
  assert.deepEqual(pane.items,[p,q,b,c,a]);
  assert.ok(reorderTab(pane,c,b));
  assert.ok(reorderTab(pane,q,p));
  assert.equal(reorderTab(pane,p,c),false);
  assert.equal(reorderTab(pane,c,c),false);
  assert.equal(reorderTab(pane,{},a),false);
  assert.equal(reorderTab(pane,a,{}),false);
  assert.deepEqual(pane.items,[q,p,c,b,a]);
  assert.equal(pane.active,b);
  const {current} = await reopen(captureWorkspaces([w],w));
  assert.deepEqual(current.layout.focus.items.map(t=>t.path??t.number),["pin.md",1,"b.png",2,"a.md"]);
  assert.deepEqual(current.layout.focus.items.map(t=>!!t.pinned),[true,true,false,false,false]);
  assert.equal(current.layout.focus.active.number,2);
});

test("Reload binds each project to its own running terminals, never disk resume commands", () => {
  const live = [1, 2, 3, 4].map(id => ({
    path: "/" + id + "/api", tabs: [{terminal: id, number: 1}]
  }));
  live[0].tabs.push({terminal: 5, number: 2});
  const saved = {selected: "/1/api", workspaces: [
    {path:"/1/api", active:1, tabs:[
      {kind:"terminal", terminal:2, number:1, name:"wrong"},
      {kind:"terminal", terminal:5, number:2, name:"second", codex:{id:"old"}},
      {kind:"terminal", terminal:5, number:3},
      {kind:"editor", path:"src/main.rs"},
    ]},
    {path:"/closed", tabs:[{kind:"terminal", terminal:99}]}
  ]};
  const current = reloadSession(live, saved);
  assert.equal(current.workspaces.length, 4);
  assert.equal(current.workspaces[0].tabs[current.workspaces[0].active].name, "second");
  assert.equal(current.workspaces[0].tabs[1].path, "src/main.rs");
  for (const frame of [current, reloadSession(live), reloadSession(live, current)]) {
    const ids = frame.workspaces.flatMap(w=>w.tabs.filter(t=>t.kind==="terminal").map(t=>{
      assert.equal(t.codex, undefined);
      assert.notEqual(t.name, "wrong");
      return t.terminal;
    }));
    assert.deepEqual(ids.sort(), [1,2,3,4,5]);
  }
  assert.deepEqual(reloadSession([], saved).workspaces, []);
});

test("Reload keeps retained file drafts without reviving saved terminals", () => {
  const live = [{path:"/one", tabs:[]}];
  const layout = {workspaces:[{path:"/one", tabs:[{kind:"editor",path:"a"}]}]};
  const draft = {text:"retained"};
  const retained = {workspaces:[{path:"/one", tabs:[
    {kind:"terminal", number:1, codex:{id:"old"}},
    {kind:"editor", path:"a", draft},
    {kind:"editor", path:"b", draft},
  ]}], recovered:[{path:"/other/c", draft}]};
  const frame = reloadSession(live, layout, retained);
  assert.deepEqual(frame.workspaces[0].tabs, [{kind:"editor", path:"a", draft}]);
  assert.deepEqual(frame.recovered, [{path:"/other/c", draft}, {path:"/one/b", draft}]);
});

test("Reload keeps the exact owner of an interrupted title, including Claude", () => {
  for (const name of ["Codex", "Claude Code"]) {
    const live = [{ path: "/a/api", tabs: [{ terminal: 11, number: 1 }] }];
    const item = { kind:"terminal", number:1, terminalId:()=>11,
      agent:{name, pid:45, started:"first", save:{id:"x"}, pendingName:"초안", pendingTarget:"x"} };
    const capture = () => {
      const layout = captureWorkspaces([{path:"/a/api",items:[item]}]);
      return reloadSession(live,layout).workspaces[0].tabs[0];
    };
    for (const field of ["pendingName", "heldName", "writingName", "confirmName", "pausedName", "failedName"]) {
      if (field !== "pendingName") item.agent[field] = {id:"x",value:"초안"};
      const tab = capture();
      assert.equal(tab.nameDraft?.id,"x",field);
      assert.equal(tab.nameDraft.agent,name);
      assert.equal(tab.nameDraft.value,"초안");
      assert.equal(tab.codexDraft,undefined);
      delete item.agent[field];
      delete item.agent.pendingName;
    }
  }
});
