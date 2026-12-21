import test from "node:test";
import assert from "node:assert/strict";
import { createDirectoryRequest, currentContext, fileIcon, markRecentFile, menuContext } from "./explorer.js";

test("the file explorer can distinguish familiar types and fall back to a generic icon", () => {
  assert.equal(fileIcon("UI.TSX"), "file-code");
  assert.equal(fileIcon("README.md"), "file-text");
  assert.equal(fileIcon("settings.json"), "file-data");
  assert.equal(fileIcon(".gitignore"), "file-data");
  assert.equal(fileIcon("화면.png"), "file-image");
  assert.equal(fileIcon("LICENSE"), "file");
  assert.equal(fileIcon("mystery.unknown"), "file");
});

test("only the current directory request applies a result or a failure", async () => {
  const pending = [];
  const result = [];
  const load = createDirectoryRequest(
    () => new Promise((resolve, reject) => pending.push({ resolve, reject })),
    entries => result.push(entries),
    error => result.push(error.message),
  );
  const outdated = load();
  const current = load();
  pending[1].resolve(["new.md"]);
  await current;
  pending[0].reject(new Error("old request failed"));
  await outdated;
  assert.deepEqual(result, [["new.md"]]);
});

test("recent tree markers follow the visible file, including late expansion and eviction", () => {
  const attrs = new Map();
  const button = {
    dataset: { path: "nested/README.md" },
    setAttribute: (key, value) => attrs.set(key, value),
    removeAttribute: key => attrs.delete(key),
    toggleAttribute: (key, value) => value ? attrs.set(key, "") : attrs.delete(key),
  };
  markRecentFile(button, false);
  assert.ok(attrs.has("data-recent"));
  assert.match(attrs.get("aria-label"), /README.md/);
  markRecentFile(button, true);
  assert.ok(!attrs.has("data-recent"));
  assert.ok(!attrs.has("aria-label"));
  markRecentFile(button, false);
  markRecentFile(button, undefined);
  assert.ok(!attrs.has("data-recent"));
});

test("folder and empty space commands stay in their original workspace", () => {
  const file = menuContext(7, "src/한글 예제.ts", false);
  const folder = menuContext(7, "src", true);
  assert.equal(file.dir, "src");
  assert.equal(folder.dir, "src");
  assert.equal(menuContext(7, "", true).dir, "");
  const row = { getClientRects: () => [1] };
  const rows = new Map([["src", row]]);
  assert.equal(currentContext(folder, 8, true, row, rows), false);
  assert.equal(currentContext(folder, 7, false, row, rows), false);
  assert.equal(currentContext(folder, 7, true, row, rows), true);
  row.getClientRects = () => [];
  assert.equal(currentContext(folder, 7, true, row, rows), false);
  row.getClientRects = () => [1];
  rows.set("src", { ...row });
  assert.equal(currentContext(folder, 7, true, row, rows), false);
});
