import { test } from "node:test";
import assert from "node:assert/strict";
import * as recovery from "./recovery.js";

test("buffer edits, defer composition, serialize retries and stay idle", async t => {
  t.mock.timers.enable({apis:["setTimeout"]});
  let value = "one", composing = true, release;
  const writes = [], errors = [];
  const queue = recovery.checkpoints({
    composing: () => composing,
    read: () => value,
    write: async draft => {
      writes.push(draft);
      if (draft === "one") await new Promise(resolve => release = resolve);
      if (draft === "two") throw Error("full");
    },
    warn: value => errors.push(value),
  });
  queue.change();
  t.mock.timers.tick(4000);
  assert.equal(writes.length,0);
  composing = false;
  for (let i=0;i<12;i++) queue.change();
  t.mock.timers.tick(600);
  await new Promise(setImmediate);
  assert.deepEqual(writes,["one"]);
  value="two";
  queue.change();
  const pending = queue.flush();
  assert.deepEqual(writes,["one"]);
  release();
  await pending;
  assert.equal(errors.at(-1),true);
  value="three";
  await queue.flush();
  assert.equal(errors.at(-1),false);
  t.mock.timers.tick(60000);
  await queue.flush();
  assert.deepEqual(writes,["one","two","three"]);
});

test("match a recovery only to the same document and never replace a different draft", () => {
  const draft = {text:"local", target:"/a/api/x", base:"base"};
  const entry = {root:"/a/api", path:"x", draft};
  const item = {kind:"editor",path:"x",draft:()=>draft,dirty:()=>true};
  assert.equal(recovery.destination(entry, "/a/api", item),"duplicate");
  assert.equal(recovery.destination(entry, "/b/api", item),"unavailable");
  assert.equal(recovery.destination(entry, "/a/api", {...item, draft:()=>({...draft,text:"other"})}),"occupied");
  assert.equal(recovery.destination(entry, "/a/api", {...item, draft:()=>({...draft,target:"/a/api/other"})}),"unavailable");
  assert.equal(recovery.destination(entry, "/a/api", {...item, dirty:()=>false}),"restore");
});

test("wait for an earlier checkpoint before saving or moving, forget only after success", async t => {
  t.mock.timers.enable({apis:["setTimeout"]});
  const log = [];
  let release;
  const queue = recovery.checkpoints({
    composing: () => false, read: () => "old", warn() {},
    write: async value => {
      if (value === "old") await new Promise(resolve => release = resolve);
      log.push(value);
    },
  });
  queue.change();
  t.mock.timers.tick(501);
  const clear = queue.clear();
  release();
  await clear;
  t.mock.timers.tick(6000);
  assert.deepEqual(log,["old",null]);
});

test("continuous typing reaches the deadline and idle selection moves coalesce", async t => {
  t.mock.timers.enable({apis:["setTimeout"]});
  const writes = [];
  let pos = 0;
  const queue = recovery.checkpoints({
    composing: () => false, read: () => pos,
    write: async n => writes.push(n), warn() {},
  });
  for (let i = 1; i <= 30; i++) {
    pos = i;
    queue.change();
    t.mock.timers.tick(100);
  }
  await new Promise(setImmediate);
  assert.deepEqual(writes,[30]);
  for (let i=0; i<8; i++) {
    pos++;
    queue.change(true);
    t.mock.timers.tick(100);
  }
  assert.deepEqual(writes,[30]);
  await queue.flush();
  assert.deepEqual(writes,[30,38]);
});
