import assert from "node:assert/strict";
import { test } from "node:test";
import { captureWorkspaces, restoreWorkspaces } from "./workspace-session.js";

test("records actual workspace order and only persisted tabs", () => {
  const terminal = { kind: "terminal", number: 3 };
  const editor = { kind: "editor", path: "README.md" };
  const second = { path: "/b/api", items: [] };
  const first = { path: "/a/api", items: [terminal, { kind: "utility" }, editor], active: editor };
  assert.deepEqual(captureWorkspaces([first, second], second), {
    version: 1, selected: second.path, recovered: [], workspaces: [
      { path: first.path, active: 1, tabs: [terminal, editor] },
      { path: second.path, active: null, tabs: [] },
    ],
  });
});

test("restores in order, skips an unavailable workspace and de-duplicates folders", async () => {
  const folders = [];
  const items = [];
  const failures = [];
  const opened = await restoreWorkspaces({ selected: "/missing/api", workspaces: [
    { path: "/missing/api", active: 0, tabs: [{ kind: "terminal", number: 1 }] },
    { path: "/a/api", active: 1, tabs: [{ kind: "editor", path: "missing" }, { kind: "terminal", number: 3 }] },
    { path: "/a/api", active: null, tabs: [] },
    { path: "/b/api", active: null, tabs: [] },
  ] }, async path => {
    if (path.startsWith("/missing")) throw new Error("missing folder");
    const folder = { path };
    folders.push(folder);
    return folder;
  }, async (_, tab) => {
    if (tab.path === "missing") throw new Error("missing file");
    return tab;
  }, (folder, item) => items.push([folder.path, item?.number]), path => failures.push(path));

  assert.deepEqual(folders.map(f => f.path), ["/a/api", "/b/api"]);
  assert.deepEqual(items, [["/a/api", 3], ["/b/api", undefined]]);
  assert.deepEqual(failures, ["/missing/api", "/a/api/missing"]);
  assert.equal(opened, folders[0]);
});

test("captures and restores names in the workspace that owns each terminal", async () => {
  const a = { path: "/a/api", items: [
    { kind: "terminal", number: 1, customName: "결제 오류", terminalId: () => 21 },
    { kind: "terminal", number: 2 },
  ] };
  const b = { path: "/b/api", items: [{ kind: "terminal", number: 1, customName: "Review" }] };
  a.active = a.items[0];
  b.active = b.items[0];
  const session = captureWorkspaces([a, b], b);
  assert.deepEqual(session.workspaces[0].tabs, [
    { kind: "terminal", number: 1, terminal: 21, name: "결제 오류" },
    { kind: "terminal", number: 2 },
  ]);
  const restored = [];
  await restoreWorkspaces(session, async path => ({ path }), async (_, tab) => tab,
    (workspace, active) => restored.push([workspace.path, active.number, active.name]), assert.fail);
  assert.deepEqual(restored, [["/a/api", 1, "결제 오류"], ["/b/api", 1, "Review"]]);
});

test("keeps only explicitly retained drafts and surfaces a draft whose file cannot reopen", async () => {
  const draft = { text: "draft", base: "original", selectionStart: 2, selectionEnd: 3 };
  const file = { kind: "editor", path: "README.md", draft: () => draft };
  const discarded = { kind: "editor", path: "other.md", draft: () => assert.fail("discarded draft read") };
  const workspace = { path: "/a/api", items: [file, discarded], active: file };
  const session = captureWorkspaces([workspace], workspace, new Set([file]));
  assert.equal(session.workspaces[0].tabs[0].draft, draft);
  assert.equal(session.workspaces[0].tabs[1].draft, undefined);
  const recovery = [];
  await restoreWorkspaces(session, async path => ({ path }), async () => { throw Error("missing"); },
    () => {}, (_path, _error, drafts) => recovery.push(...drafts));
  assert.deepEqual(recovery, [{ path: "/a/api/README.md", draft }]);
});
