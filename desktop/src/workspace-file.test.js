import test from "node:test";
import assert from "node:assert/strict";
import { openSelectedFile } from "./workspace-file.js";

function fixture(destination, sent = destination) {
  const workspace = { id: 17, opening: new Map(), lastOpen: 0, items: [] };
  const requests = [], tabs = [];
  const invoke = async (name, args) => {
    requests.push(name);
    assert.equal(args.id, workspace.id);
    if (name === "inspect_workspace_file") return [{identity:"original"}, destination];
    assert.equal(name, "open_terminal_file");
    assert.equal(args.expected.identity, "original");
    if (sent instanceof Error) throw sent;
    return sent;
  };
  const open = (path, active = () => true) => openSelectedFile(workspace, path, active, invoke, () => {
    tabs.push(path);
    return "tab";
  });
  return {workspace, requests, tabs, open};
}

test("direct file activation accepts a disk image or Finder without a tab", async () => {
  for (const [kind, result] of [["application","application"], ["application","finder"], ["finder","finder"]]) {
    const {open,tabs,requests} = fixture(kind, result);
    assert.equal(await open(kind === "finder" ? "run.command" : "Burim.dmg"), true);
    assert.deepEqual(tabs, []);
    assert.deepEqual(requests, ["inspect_workspace_file","open_terminal_file"]);
  }
  const failed = fixture("application", new Error("Finder unavailable"));
  await assert.rejects(failed.open("binary"), /Finder unavailable/);
  assert.equal(failed.workspace.opening.size, 0);
});

test("text, supported previews and existing drafts stay internal, even when opening fails", async () => {
  for (const path of ["a.png","b.JPG","c.pdf","s.svg","data.csv","data.json","설명.md","index.html","한글.HTM"]) {
    const {open,requests} = fixture("application");
    assert.equal(await open(path), "tab");
    assert.deepEqual(requests, ["inspect_workspace_file"]);
  }
  assert.equal(await fixture("editor").open("SHA256SUMS"), "tab");
  const {workspace,open} = fixture("application");
  workspace.items.push({path:"existing",dirty:()=>true});
  assert.equal(await open("existing"), "tab");
  assert.equal(await openSelectedFile(workspace, "bad.txt", () => true, async () => [{}, "editor"], () => undefined), undefined);
  assert.equal(await fixture("finder").open("executable.png"), true);
});

test("cancellation, newer choices and repeat activation cannot dispatch stale external requests", async () => {
  const {workspace,requests,open} = fixture("application");
  let current = true;
  const pending = open("a.dmg", () => current);
  current = false;
  assert.equal(await pending, false);
  const first = open("b.dmg");
  const second = open("c.dmg");
  assert.equal(await open("c.dmg"), false);
  assert.equal(await first, false);
  assert.equal(await second, true);
  assert.equal(requests.filter(name => name === "open_terminal_file").length,1);
  assert.equal(workspace.opening.size,0);
});
