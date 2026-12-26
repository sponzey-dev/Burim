import test from "node:test";
import assert from "node:assert/strict";
import { workspaceInsertion, workspaceDropSide } from "./split-view.js";

test("workspace edges use viewport coordinates and outer frame minimums", () => {
  const frame = {
    clientWidth: 606, clientHeight: 416,
    getBoundingClientRect() {
      return { left: 241, top: 90, width: this.clientWidth, height: this.clientHeight };
    },
  };
  const side = (x, y) => workspaceDropSide(frame, x, y, [300,205]);
  assert.equal(side(244,280),"left");
  assert.equal(side(845,280),"right");
  assert.equal(side(560,96),"top");
  assert.equal(side(560,505),"bottom");
  assert.equal(side(560,300),undefined);
  assert.equal(side(240,300),undefined);
  assert.equal(side(243,91),"top");
  frame.clientWidth--;
  assert.equal(side(244,280),undefined);
  assert.equal(side(560,96),"top");
  frame.clientHeight--;
  assert.equal(side(560,96),undefined);
});

test("tab insertion follows scrolled midpoints and stays inside the pin group", async () => {
  const { tabInsertion } = await import("./split-view.js");
  const items = [-80,0,80,160,240].map((left,i) => ({
    pinned:i<2, row:{getBoundingClientRect:()=>({left,width:80})},
  }));
  const [p,q,a,b,c] = items;
  assert.equal(tabInsertion(items,a,199),undefined);
  assert.deepEqual(tabInsertion(items,a,201),{target:b,edge:"after"});
  assert.deepEqual(tabInsertion(items,a,480),{target:c,edge:"after"});
  assert.deepEqual(tabInsertion(items,c,25),{target:a,edge:"before"});
  assert.deepEqual(tabInsertion(items,p,280),{target:q,edge:"after"});
  assert.equal(tabInsertion(items,q,280),undefined);
  assert.equal(tabInsertion(items,{},0),undefined);
});

test("workspace insertion respects whole groups, scroll and no-op boundaries", () => {
  const [a,b,c] = [[-30,60],[30,180],[210,60]].map(([top,height]) => ({
    getBoundingClientRect: () => ({top,height}),
  }));
  const groups = [a,b,c];
  assert.deepEqual(workspaceInsertion(groups, c, -1), {group:a, edge:"before"});
  assert.deepEqual(workspaceInsertion(groups, c, 119), {group:b, edge:"before"});
  assert.deepEqual(workspaceInsertion(groups, a, 121), {group:b, edge:"after"});
  assert.deepEqual(workspaceInsertion(groups, a, 290), {group:c, edge:"after"});
  assert.equal(workspaceInsertion(groups, c, 121), undefined);
  assert.equal(workspaceInsertion(groups, b, 151), undefined);
  assert.equal(workspaceInsertion(groups, a, 41), undefined);
  assert.equal(workspaceInsertion([a,b], c, 1), undefined);
});
