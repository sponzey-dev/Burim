import test from "node:test";
import assert from "node:assert/strict";
import { navigateTree, Locations } from "./navigation.js";

test("only load the active path, abort on collapse or a different project", async () => {
  const calls = [];
  const file = {};
  const src = {children:new Map([["src/lib",{folder:{children:new Map([["src/lib/a.ts",file]])}}]])};
  const root = {children:new Map([["src",{folder:src}]])};
  let current = true;
  const walk = () => navigateTree(root,"src/lib/a.ts",()=>current,async () => true,
    path => calls.push(path));
  assert.equal(await walk(),file);
  assert.deepEqual(calls,["src","src/lib"]);
  const pending = walk();
  current = false;
  assert.equal(await pending,undefined);
  assert.equal(calls.length,2);
});

test("positions coalesce typing, follow moves, skip removed files and branch after back", () => {
  const h = new Locations();
  h.visit("a",42); h.visit("a",75,"edit"); h.visit("a",76,"edit");
  h.visit("b",3); h.visit("other",4);
  h.relocate("b"); h.relocate("a","renamed");
  assert.deepEqual(h.step(-1),{path:"renamed",offset:76});
  assert.equal(h.step(-1).offset,42);
  assert.equal(h.step(1).offset,76);
  h.visit("new",0);
  assert.equal(h.step(1),undefined);
});

test("opening a file then editing or jumping records only the destination", () => {
  const h = new Locations();
  h.visit("a",0,"open"); h.visit("a",401);
  h.visit("b",0,"open"); h.visit("b",4,"edit"); h.visit("b",4,"open");
  assert.deepEqual(h.step(-1),{path:"a",offset:401});
  assert.equal(h.step(1).offset,4);
});

test("reopen is project local, records only file paths and tracks folder changes", async () => {
  const { ClosedFiles } = await import("./navigation.js");
  const a = new ClosedFiles(), b = new ClosedFiles();
  const file = {kind:"editor", path:"src/file", draft:()=>assert.fail("no draft")};
  a.record(file);
  a.record({kind:"viewer", path:"a.png"});
  a.record(file);
  a.record({kind:"viewer", path:"src/deleted.pdf"});
  a.record({kind:"terminal", path:"wrong"});
  b.record(file);
  a.relocate("src/deleted.pdf");
  a.relocate("src","lib");
  const opened = [];
  const open = path => !!opened.push(path);
  for (const history of [a,b,a,a]) await history.reopen(open);
  assert.deepEqual(opened,["lib/file","src/file","a.png"]);
  assert.equal(a.available,false);
});

test("a pending reopen blocks repeats and an interrupted open keeps the entry", async () => {
  const { ClosedFiles } = await import("./navigation.js");
  const history = new ClosedFiles();
  history.record({kind:"editor",path:"A"});
  let finish;
  const pending = history.reopen(() => new Promise(resolve=>{finish=resolve;}));
  await history.reopen(()=>assert.fail("duplicate"));
  finish(false);
  await pending;
  assert.equal(history.available,true);
  await history.reopen(path=>path==="A");
  assert.equal(history.available,false);
});
