import test from "node:test";
import assert from "node:assert/strict";
import { createDirectoryRequest, fileIcon, fileRevealAction, markRecentFile } from "./explorer.js";

test("Finder uses the context row and ignores a hidden or replaced row", async () => {
  const path = "자료/한글 샘플 #1.py";
  const row = { dataset: { path }, getClientRects: () => [1] };
  const rows = new Map([[path, row], ["draft.py", { selected: true }]]);
  const calls = [];
  const show = fileRevealAction(7, row, rows, (...args) => calls.push(args));
  await show();
  row.getClientRects = () => [];
  await show();
  row.getClientRects = () => [1];
  rows.set(path, { ...row });
  await show();
  assert.deepEqual(calls, [["editor_reveal_file", { id: 7, path }]]);
});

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
