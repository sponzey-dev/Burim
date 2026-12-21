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
