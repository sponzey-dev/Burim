import assert from "node:assert/strict";
import test from "node:test";
import { changesForPath, lineRange, sameChange, reviewQueue } from "./git-review.js";

test("an index version and a saved version can share a path without sharing selection", () => {
  const key = { path: "src/config.ts", staged: true };
  assert.ok(sameChange(key, { ...key, status: "modified" }));
  assert.ok(!sameChange(key, { ...key, staged: false }));
  assert.ok(!sameChange(key, { ...key, path: "other/config.ts" }));
});

test("source selection requires the same clean version and current line", () => {
  const line = { base: "a", number: 2, text: "한글" };
  const source = "😀\n한글\n";
  assert.deepEqual(lineRange(source, "a", false, line), { start: 3, end: 5 });
  assert.equal(lineRange(source, "a", true, line), null);
  assert.equal(lineRange(source, "b", false, line), null);
  assert.equal(lineRange(source, "a", false, { ...line, number: null }), null);
  assert.equal(lineRange(source, "a", false, { ...line, text: "other" }), null);
});

test("pending events collapse into one read, late results cannot overwrite another project", async () => {
  const seen = [], pending = [];
  const request = reviewQueue(id => new Promise(resolve => pending.push([id, resolve])),
    (id, data) => seen.push([id, data]));
  request("A");
  request("A");
  request("B");
  assert.equal(pending.length, 1);
  pending.shift()[1]("late");
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(pending[0][0], "B");
  pending.shift()[1]("selected");
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(seen, [["B", "selected"]]);
});

test("recent changes select both versions, scoped paths and confirmed rename sources", () => {
  const index = { path: "src/app.ts", previous: "old.ts", staged: true };
  const disk = { path: "src/app.ts", staged: false };
  const entries = [index, disk, { path: "other/app.ts", staged: true }];
  assert.deepEqual(changesForPath(entries, "src/app.ts"), [index, disk]);
  assert.deepEqual(changesForPath(entries, "old.ts"), [index]);
  assert.deepEqual(changesForPath(entries, "app.ts"), []);
});

test("tree status keeps both bases at the destination, separate from a reused rename source", async () => {
  const {treeStatus} = await import("./git-review.js");
  const renamed = {path:"new", previous:"old", staged:true, status:"renamed"};
  const untracked = {path:"old", staged:false, status:"untracked"};
  const modified = {path:"new", staged:false, status:"modified"};
  const state = treeStatus({entries:[modified, renamed, untracked]});
  assert.deepEqual(state.paths.get("new"), [renamed, modified]);
  assert.deepEqual(state.paths.get("old"), [untracked]);
  assert.equal(treeStatus(null).kind, "none");
  assert.equal(treeStatus({failed:true}).kind, "failed");
  assert.equal(treeStatus({entries:[]}).kind, "repo");
});

test("visible trees receive full status, late projects and successful probes cannot erase it", async t => {
  const {setupGitReview} = await import("./git-review.js");
  globalThis.document = {hidden:false};
  t.after(()=>{delete globalThis.document;});
  const seen=[], pending=[];
  const project = id => ({id,items:[],explorer:{setGitStatus:s=>seen.push([id,s.kind])}});
  const a=project(1), b=project(2);
  let owner=a;
  const tree={hidden:false};
  const review=setupGitReview({tree,list:{hidden:true},toggle:{},current:()=>owner,
    invoke:(_,args)=>new Promise(resolve=>pending.push({args,resolve}))});
  const finish = async result => {
    pending.shift().resolve(result);
    await new Promise(setImmediate);
  };
  review.refresh();
  assert.equal(pending[0].args.probe,false);
  owner=b;
  review.refresh();
  owner=a;
  review.refresh();
  await finish(null);
  assert.deepEqual(seen,[]);
  assert.equal(pending[0].args.id,1);
  await finish({entries:[]});
  tree.hidden=true;
  review.refresh();
  assert.equal(pending[0].args.probe,true);
  await finish({entries:[]});
  assert.deepEqual(seen,[[1,"repo"]]);
  tree.hidden=false;
  review.refresh();
  await finish(null);
  assert.deepEqual(seen.at(-1),[1,"none"]);
});

test("a live tree path never opens the file renamed away from it", () => {
  const rename={path:"new",previous:"old",staged:true,status:"renamed"};
  const next={path:"old",staged:false,status:"untracked"};
  assert.deepEqual(changesForPath([rename,next],"old"),[next]);
  assert.deepEqual(changesForPath([rename],"old",{fromTree:true}),[]);
  assert.deepEqual(changesForPath([rename],"old"),[rename]);
});

test("comparison choices return focus on Escape and are discarded after a tab change", async t => {
  const {setupGitReview} = await import("./git-review.js");
  const element = () => ({
    setAttribute(){}, append(...children){this.children=children;},
    replaceChildren(...children){this.children=children;},
    getClientRects(){return [1];}, remove(){this.removed=true;},
    focus(){document.activeElement=this;},
  });
  const trigger=element(), line=element();
  globalThis.document={createElement:element,hidden:false,activeElement:trigger};
  t.after(()=>{delete globalThis.document;});
  const workspace={id:1,items:[],active:{},explorer:{setGitStatus(){}}};
  const review=setupGitReview({tree:{hidden:false},list:{hidden:true},toggle:{},current:()=>workspace,
    invoke:async()=>({entries:[true,false].map(staged=>({path:"a",status:"modified",staged}))})});
  review.refresh();
  review.compare(workspace,"a",line,trigger);
  await new Promise(setImmediate);
  const note=line.children[0];
  assert.equal(document.activeElement,note.children[0]);
  note.onkeydown({key:"Escape",preventDefault(){},stopPropagation(){}});
  assert.ok(note.removed);
  assert.equal(document.activeElement,trigger);
  review.compare(workspace,"a",line,trigger);
  workspace.active={};
  await new Promise(setImmediate);
  assert.ok(line.children[0].removed);
});

test("Git layouts share change boundaries, source order and line endings across gaps", async () => {
  const {gitBlocks} = await import("./git-review.js");
  const lines = [
    {old:8,text:"a"}, {old:9,text:"b"},
    {new:8,text:"a1"}, {new:9,text:"",ending:"CRLF"}, {new:10,text:"b1"},
    {old:10,new:11,text:"context"},
    {new:12,text:"extra",ending:"none"},
    {old:49,text:"deleted"},
  ];
  const blocks = gitBlocks(lines);
  const changes = blocks.filter(b => b.changed);
  assert.deepEqual(changes.map(b => [b.before.length,b.after.length]), [[2,3],[0,1],[1,0]]);
  assert.deepEqual(blocks.map(b => b.gap ? "gap" : b.changed ? "edit" : b.line.text),
    ["gap","edit","context","edit","gap","edit"]);
  assert.deepEqual(blocks.flatMap(b => b.gap ? [] : b.changed ? [...b.before,...b.after] : [b.line]),lines);
  assert.equal(changes[0].after[1].ending,"CRLF");
  assert.equal(changes[1].after[0].ending,"none");
  assert.deepEqual(gitBlocks([]),[]);
  assert.equal(gitBlocks([{old:1,new:1,text:"same"}]).some(b=>b.changed),false);
  assert.equal(gitBlocks([{old:1},{old:2}])[0].after.length,0);
  assert.equal(gitBlocks([{new:1},{new:2}])[0].before.length,0);
});

test("Git view follows pane width only in auto and clamps navigation after refresh", async () => {
  const {diffLayout, changePosition} = await import("./git-diff.js");
  assert.equal(diffLayout("auto",280),"unified");
  assert.equal(diffLayout("auto",820),"split");
  assert.equal(diffLayout("unified",820),"unified");
  assert.equal(diffLayout("split",280),"split");
  assert.deepEqual(changePosition(0,0), {index:-1,previous:false,next:false});
  assert.deepEqual(changePosition(3,1), {index:0,previous:false,next:false});
  assert.deepEqual(changePosition(-1,5), {index:0,previous:false,next:true});
  assert.deepEqual(changePosition(1,5), {index:1,previous:true,next:true});
  assert.deepEqual(changePosition(4,3), {index:2,previous:true,next:false});
});

test("file neighbors use current path and group, including unreadable and untracked entries", async () => {
  const {fileNeighbors} = await import("./git-review.js");
  const a = {path:"a", staged:true};
  const b = {path:"b", staged:true};
  const x = {path:"a", staged:false};
  const y = {path:"bin", staged:false, status:"conflict"};
  const z = {path:"new", staged:false, status:"untracked"};
  const entries = [a,x,b,y,z];
  assert.deepEqual(fileNeighbors(entries,{...a}),[undefined,b]);
  assert.deepEqual(fileNeighbors(entries,b),[a,undefined]);
  assert.deepEqual(fileNeighbors(entries,x),[undefined,y]);
  assert.deepEqual(fileNeighbors(entries,y),[x,z]);
  assert.deepEqual(fileNeighbors([z,y,x],y),[z,x]);
  for (const subset of [[a,b],[y],[x,z],[]]) {
    assert.deepEqual(fileNeighbors(subset,y),[undefined,undefined]);
  }
});

test("a review path can follow a rename, but an old choice cannot replace a newer interval", async t => {
  const {setupGitReview} = await import("./git-review.js");
  const element=()=>({setAttribute(){},append(...children){this.children=children;},
    replaceChildren(...children){this.children=children;},getClientRects(){return [1];},
    remove(){this.removed=true;},focus(){document.activeElement=this;}});
  const trigger=element(),line=element(),tab={kind:"review"};
  globalThis.document={createElement:element,hidden:false,activeElement:trigger};
  t.after(()=>{delete globalThis.document;});
  const workspace={id:1,items:[tab],active:tab,explorer:{setGitStatus(){}}};
  const review=setupGitReview({tree:{hidden:false},list:{hidden:true},toggle:{},current:()=>workspace,
    invoke:async()=>({entries:[true,false].map(staged=>({path:"new",previous:"old",staged,status:"renamed"}))})});
  review.refresh();
  let valid=true;
  review.compare(workspace,"old",line,trigger,()=>valid);
  await new Promise(setImmediate);
  const note=line.children[0];
  assert.equal(note.children.length,2);
  valid=false;
  note.children[0].onclick();
  assert.ok(note.removed);
  assert.equal(workspace.active,tab);
});
