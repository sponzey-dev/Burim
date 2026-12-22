import test from "node:test";
import assert from "node:assert/strict";
import { contextMenuOffset } from "./controls.js";

test("context menus start at the pointer and flip only on axes that run out of space", () => {
  assert.equal(contextMenuOffset(42, 177, 960), 42);
  assert.equal(contextMenuOffset(127, 340, 780), 127);
  assert.equal(contextMenuOffset(535, 177, 620), 358);
  assert.equal(contextMenuOffset(379, 340, 420), 39);
});

test("context menus stay in the viewport when neither side can fit the whole menu", () => {
  assert.equal(contextMenuOffset(210, 340, 420), 72);
  assert.equal(contextMenuOffset(0, 177, 620), 8);
  assert.equal(contextMenuOffset(210, 404, 420), 8);
});

test("file tools reserve the last slot for overflow only until all commands fit", async () => {
  const {visibleFileTools} = await import("./controls.js");
  assert.equal(visibleFileTools(0, 23, 6), 0);
  assert.equal(visibleFileTools(24, 23, 6), 0);
  assert.equal(visibleFileTools(46, 23, 6), 1);
  assert.equal(visibleFileTools(137.9, 23, 6), 4);
  assert.equal(visibleFileTools(138, 23, 6), 6);
  assert.equal(visibleFileTools(115, 23, 5), 5);
});
