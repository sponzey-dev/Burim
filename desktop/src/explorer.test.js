import test from "node:test";
import assert from "node:assert/strict";
import { createDirectoryRequest, fileIcon, fileRevealAction } from "./explorer.js";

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
