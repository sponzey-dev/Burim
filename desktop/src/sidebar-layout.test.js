import test from "node:test";
import assert from "node:assert/strict";
import { mergedWeights, paneHeights, moveBoundary, sidebarWidth, setupSidebarWidth } from "./sidebar-layout.js";

test("the open panes fill the available height without shrinking their headers", () => {
  const sizes = paneHeights(306, [1, 2, 1], [48, 77, 77]);
  assert.deepEqual(sizes, [74, 129, 103]);
  assert.deepEqual(paneHeights(64, [1, 2], [0, 28]), [12, 52]);
});

test("dragging the boundary changes only its adjacent panes and clamps at the minimum", () => {
  const heights = [84, 129, 93];
  const minimums = [48, 77, 77];
  assert.deepEqual(moveBoundary(heights, minimums, 0, 45), [129, 84, 93]);
  assert.deepEqual(moveBoundary(heights, minimums, 1, 100), [84, 145, 77]);
  assert.deepEqual(moveBoundary(heights, minimums, 0, -100), [48, 165, 93]);
});

test("adjusted preferences are preserved when the container recovers its height", () => {
  const preferences = [1.4, 0.6, 1];
  const minimums = [48, 77, 77];
  const normal = paneHeights(420, preferences, minimums);
  assert.deepEqual(paneHeights(202, preferences, minimums), minimums);
  assert.deepEqual(paneHeights(420, preferences, minimums), normal);
  assert.deepEqual(paneHeights(140, [1], [77]), [140]);
  assert.deepEqual(paneHeights(140, [0], [77]), [140]);
  assert.deepEqual(paneHeights(90, [1, 2], [70, 70], [30, 30]), [45, 45]);
  assert.deepEqual(paneHeights(140, [], []), []);
});

test("sidebar width reserves space for the main pane at default and minimum window sizes", () => {
  assert.deepEqual(sidebarWidth(1080), { min: 164, max: 540, current: 226 });
  assert.deepEqual(sidebarWidth(620, 410), { min: 164, max: 300, current: 300 });
  assert.equal(sidebarWidth(1080, 410).current, 410);
  assert.equal(sidebarWidth(620, -50).current, 164);
});

test("window shrink preserves the drag preference and pointer cancellation restores it", (t) => {
  let resized;
  const originalObserver = globalThis.ResizeObserver;
  globalThis.ResizeObserver = class {
    constructor(callback) { resized = callback; }
    observe() {}
  };
  t.after(() => { globalThis.ResizeObserver = originalObserver; });

  const layout = { clientWidth: 1080, style: new Map() };
  layout.style.setProperty = layout.style.set;
  const attributes = new Map();
  const handle = Object.assign(new EventTarget(), {
    setAttribute: (name, value) => attributes.set(name, value),
    removeAttribute: (name) => attributes.delete(name),
    setPointerCapture() {},
    hasPointerCapture: () => true,
    releasePointerCapture() {},
  });
  const saves = [];
  setupSidebarWidth(layout, handle, undefined, width => saves.push(width));
  const emit = (name, properties) => handle.dispatchEvent(Object.assign(new Event(name), properties));
  const pointer = { pointerId: 1, isPrimary: true, button: 0 };

  emit("pointerdown", { ...pointer, clientX: 226 });
  emit("pointermove", { ...pointer, clientX: 410 });
  emit("pointerup", pointer);
  assert.equal(layout.style.get("--sidebar-width"), "410px");
  assert.deepEqual(saves, [410]);

  layout.clientWidth = 620;
  resized();
  assert.equal(attributes.get("aria-valuenow"), 300);
  layout.clientWidth = 1080;
  resized();
  assert.equal(attributes.get("aria-valuenow"), 410);

  emit("pointerdown", { ...pointer, clientX: 410 });
  emit("pointermove", { ...pointer, clientX: 1000 });
  assert.equal(attributes.get("aria-valuenow"), 540);
  emit("pointercancel", pointer);
  assert.equal(attributes.get("aria-valuenow"), 410);
  assert.equal(attributes.has("data-dragging"), false);
  assert.deepEqual(saves, [410]);

  setupSidebarWidth(layout, handle, saves.at(-1));
  assert.equal(layout.style.get("--sidebar-width"), "410px");
});

test("the combined list inherits both old weights only once", () => {
  const weights = mergedWeights({ workspaces: 0, explorer: 2, agents: 3 });
  assert.deepEqual(weights, { workspaces: 3, explorer: 2 });
  assert.deepEqual(mergedWeights(weights), weights);
  assert.equal(mergedWeights(undefined), undefined);
});

function scrollingList() {
  const list = {
    scrollTop: 200, clientHeight: 100, clientTop: 0, max: 500,
    getBoundingClientRect: () => ({top: 60}),
    get scrollHeight() { return this.max + this.clientHeight; },
    querySelectorAll: () => rows,
  };
  const rows = [0,190,225,420].map(y => ({
    y,
    getBoundingClientRect() {
      const top = 60 + this.y - list.scrollTop;
      return this.hidden ? {top:0,bottom:0,height:0} : {top, bottom:top+35, height:35};
    },
  }));
  return {list, rows};
}

test("agent refresh keeps the same visible row through relayout and a disappearing neighbor", async () => {
  const { rememberWorkspacePosition } = await import("./sidebar-layout.js");
  const { list, rows } = scrollingList();
  const restore = rememberWorkspacePosition(list);
  rows[1].hidden = true;
  rows[2].y += 26;
  list.scrollTop -= 35;
  restore();
  assert.equal(list.scrollTop, 226);
  const again = rememberWorkspacePosition(list);
  list.max = 103;
  again();
  assert.equal(list.scrollTop, 103);
});

test("explicit jumps reveal only the target inside the workspace list, falling back to a folded title", async () => {
  const { revealWorkspaceTarget } = await import("./sidebar-layout.js");
  const { list, rows } = scrollingList();
  revealWorkspaceTarget(list, rows[0], rows[2]);
  assert.equal(list.scrollTop, 200);
  revealWorkspaceTarget(list, rows[0], rows[3]);
  assert.equal(list.scrollTop, 355);
  revealWorkspaceTarget(list, rows[0], rows[1]);
  assert.equal(list.scrollTop, 190);
  rows[1].hidden = true;
  revealWorkspaceTarget(list, rows[0], rows[1]);
  assert.equal(list.scrollTop, 0);
  revealWorkspaceTarget(list, rows[2]);
  assert.equal(list.scrollTop, 160);
});

test("the workspace heading counts registered projects once, regardless of tabs or visibility", async () => {
  const { updateWorkspaceCount } = await import("./sidebar-layout.js");
  const heading = {
    lastElementChild: {}, toggleAttribute() {},
    setAttribute(key, value) { this[key] = value; },
  };
  const open = new Map();
  const counts = [];
  const render = () => {
    updateWorkspaceCount(heading, open);
    counts.push(heading.lastElementChild.textContent);
    assert.match(heading["aria-label"], new RegExp("\\b" + open.size + "\\b"));
  };
  render();
  const first = {path:"/a/api", items:[{}, {}], agentsCollapsed:true};
  open.set(1, first);
  render();
  open.set(1, first);
  render();
  open.set(2, {path:"/b/api", items:[]});
  render();
  first.hidden = true;
  render();
  open.delete(1);
  render();
  open.delete(2);
  render();
  assert.deepEqual(counts, ["0", "1", "1", "2", "2", "1", "0"]);
});

test("folding all agents retains the project of the first visible agent", async () => {
  const { rememberWorkspacePosition } = await import("./sidebar-layout.js");
  const {list, rows} = scrollingList();
  const [title, agent, next] = rows;
  title.y = 155;
  agent.closest = () => ({querySelector: () => title});
  const restore = rememberWorkspacePosition(list, true);
  title.y = 75;
  agent.hidden = true;
  next.y = 110;
  restore();
  assert.equal(list.scrollTop, 75);
});
