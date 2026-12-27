import assert from "node:assert/strict";
import test from "node:test";
import { matchWorkspaces } from "./workspace-switch.js";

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
