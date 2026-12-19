import { test } from "node:test";
import assert from "node:assert/strict";
import { fontFamily, fontSize } from "./editor-font.js";

const defaults = "Menlo, Monaco, 'Courier New', monospace";
const supports = value => value.includes(",") && !/[;()]/.test(value);

test("editor font lists accept quotes and fall back to the macOS default stack", () => {
  assert.equal(fontFamily("  'Courier New', Menlo  ", supports),
    `'Courier New', Menlo, ${defaults}`);
  assert.equal(fontFamily("Unavailable Custom Font", supports),
    `Unavailable Custom Font, ${defaults}`);
  assert.equal(fontFamily("", supports), null);
  assert.equal(fontFamily("Menlo; color: red", supports), null);
});

test("editor size accepts decimals and CSS pixel limits", () => {
  for (const size of [6, 13.5, 100]) {
    assert.equal(fontSize(String(size)), size);
  }
  for (const invalid of ["", "5", "101", "13px", "Infinity", "0x10"]) {
    assert.equal(fontSize(invalid), null);
  }
});
