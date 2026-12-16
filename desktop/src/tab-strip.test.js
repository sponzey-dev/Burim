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
