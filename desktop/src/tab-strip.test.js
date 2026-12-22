import assert from "node:assert/strict";
import { test } from "node:test";
import { bindNewTerminalGesture } from "./tab-strip.js";

test("middle-click requests one close on the clicked tab without taking focus", async () => {
  const { bindMiddleClickClose } = await import("./tab-strip.js");
  for (const supportsAuxClick of [true, false]) {
    const rows = [new EventTarget(), new EventTarget()];
    const closed = [];
    rows.forEach((row, index) => {
      if (supportsAuxClick) row.onauxclick = null;
      bindMiddleClickClose(row, () => closed.push(index));
    });
    const send = (row, type, button) => rows[row].dispatchEvent(
      Object.assign(new Event(type, { cancelable: true }), { button }),
    );
    for (const button of [0, 2, 3]) {
      for (const type of ["mousedown", "mouseup", "auxclick"]) {
        assert.equal(send(0, type, button), true);
      }
    }
    send(0, "mousedown", 1);
    send(0, "mouseleave", 0);
    send(1, "mouseup", 1);
    send(0, "mouseup", 1);
    assert.deepEqual(closed, []);
    assert.equal(send(1, "mousedown", 1), false);
    assert.deepEqual(closed, []);
    send(1, "mouseup", 1);
    if (supportsAuxClick) assert.equal(send(1, "auxclick", 1), false);
    assert.deepEqual(closed, [1]);
  }
});

test("opens once for a primary double-click on either blank part of the tab strip", () => {
  const listeners = new Map();
  const bar = { addEventListener: (name, handler) => listeners.set(name, handler) };
  const tabs = {};
  const gap = {};
  const project = {};
  const opened = [];
  let selected = project;
  bindNewTerminalGesture(bar, tabs, gap, () => selected, workspace => opened.push(workspace));

  assert.equal(listeners.has("click"), false);
  const clickTwice = listeners.get("dblclick");
  clickTwice({ target: {}, button: 0 });
  clickTwice({ target: tabs, button: 1 });
  clickTwice({ target: tabs, button: 0 });
  clickTwice({ target: gap, button: 0 });
  selected = undefined;
  clickTwice({ target: gap, button: 0 });
  assert.deepEqual(opened, [project, project]);
});

test("only a primary double click on the tab label toggles its pane", async () => {
  const { bindPaneZoom } = await import("./tab-strip.js");
  const tab = new EventTarget();
  let toggles = 0;
  bindPaneZoom(tab, () => toggles++);
  for (const [type,button] of [["click",0],["dblclick",1],["dblclick",0]]) {
    const event = new Event(type);
    Object.assign(event, {button});
    tab.dispatchEvent(event);
  }
  assert.equal(toggles,1);
});

test("close others protects pins, drafts, busy files, processes and sibling panes", async () => {
  const {otherSavedFiles, closeSavedFiles} = await import("./tab-strip.js");
  const editor = () => ({kind:"editor", dirty:()=>false, busy:()=>false, lockPath() {}});
  const keep = editor(), clean = editor(), late = editor(), moved = editor(), image = {...editor(),kind:"viewer"};
  const pane = {items:[keep,clean,late,moved,image,{...editor(),pinned:true},
    {...editor(),dirty:()=>true},{...editor(),busy:()=>true},{kind:"terminal"},{kind:"review"}]};
  const sibling = {items:[editor()]};
  const targets = otherSavedFiles(pane,keep);
  assert.deepEqual(targets,[clean,late,moved,image]);
  assert.deepEqual(otherSavedFiles(sibling,keep),[]);
  const closed = [];
  await closeSavedFiles(pane,keep,targets,async item=>{
    closed.push(item);
    late.dirty = () => true;
    if (item === clean) sibling.items.push(...pane.items.splice(pane.items.indexOf(moved),1));
  });
  assert.deepEqual(closed,[clean,image]);
});

test("an error unlocks the file and stops the batch without touching further tabs",async () => {
  const {closeSavedFiles} = await import("./tab-strip.js");
  const keep = {kind:"terminal"}, locks = [];
  const file = {kind:"editor",dirty:()=>false,busy:()=>false,lockPath:value=>locks.push(value)};
  const pane = {items:[keep,file,{...file}]};
  await assert.rejects(closeSavedFiles(pane,keep,pane.items.slice(1),async()=>{throw Error("failed")}),/failed/);
  assert.deepEqual(locks,[true,false]);
});
