import test from "node:test";
import assert from "node:assert/strict";
import { workspaceDropSide } from "./split-view.js";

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
