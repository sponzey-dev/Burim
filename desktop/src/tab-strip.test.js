import assert from "node:assert/strict";
import { test } from "node:test";
import { bindNewTerminalGesture } from "./tab-strip.js";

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
