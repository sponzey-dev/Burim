import assert from "node:assert/strict";
import test from "node:test";
import { createConversationQuickOpen, loadQuickOpen, matchConversations } from "./conversation-quick-open.js";

const a = { name: "api", path: "/client-a/api" };
const b = { name: "api", path: "/client-b/api" };
const results = [
  { workspace: a, entry: { id: "a-1", name: "결제 확인", agent: "codex", confirmedAt: 50, pinned: false } },
  { workspace: b, entry: { id: "b-1", name: "결제 확인", agent: "claude", confirmedAt: 20, pinned: true } },
  { workspace: a, entry: { id: "a-2", name: null, agent: "codex", confirmedAt: null, pinned: true } },
  { workspace: b, entry: { id: "b-2", name: "Checkout", agent: "claude", confirmedAt: 60, pinned: false } },
];
const ids = query => matchConversations(results, query).map(({ entry }) => entry.id);

test("sorts pinned conversations first and by confirmation time within each group", () => {
  assert.deepEqual(ids(""), ["b-1", "a-2", "b-2", "a-1"]);
  assert.deepEqual(results.map(({ entry }) => entry.id), ["a-1", "b-1", "a-2", "b-2"]);
});

test("finds saved names, agents, and project names and paths", () => {
  assert.deepEqual(ids(" 결제 ".normalize("NFD")), ["b-1", "a-1"]);
  assert.deepEqual(ids("CHECKOUT"), ["b-2"]);
  assert.deepEqual(ids("codex"), ["a-2", "a-1"]);
  assert.deepEqual(ids("Claude Code"), ["b-1", "b-2"]);
  assert.deepEqual(ids("/client-b/api"), ["b-1", "b-2"]);
  assert.deepEqual(ids("api"), ["b-1", "a-2", "b-2", "a-1"]);
  assert.deepEqual(ids("missing"), []);
  const nested = {workspace: a, entry: {...results[0].entry, cwd: "/client-a/api/src/sub"}};
  assert.deepEqual(matchConversations([...results,nested], "src/sub"), [nested]);
});

test("combines local and saved by workspace, preserving pins, sorting activity and matching only the visible ID suffix", async () => {
  const x = { ...results[2].entry, id: "x-abcd1234" };
  const y = { id: "hidden-abcd1234", agent: "codex", source: "file", modifiedAt: 80 };
  const z = { id: "z-12345678", agent: "codex", source: {}, modifiedAt: 10 };
  const rows = [];
  const saved = async space => ({ entries: space === a ? [x, results[3].entry] : [] });
  const local = async space => ({ entries: space === a ? [y, {...x, pinned: false}, z, z] : [y] });
  const updates = new Map();
  await loadQuickOpen([a, b], saved, local, (space, entries) => updates.set(space, entries));
  for (const [workspace, entries] of updates) for (const entry of entries) rows.push({workspace, entry});
  assert.deepEqual(matchConversations(rows, "").map(r => r.entry), [x, y, y, results[3].entry, z]);
  assert.deepEqual(matchConversations(rows, "ABCD12").map(r => r.workspace), [a, a, b]);
  assert.deepEqual(matchConversations(rows, "hidden"), []);
});

test("a delayed or failed source does not hide other results or trigger new lookups", async () => {
  const slow = Promise.withResolvers();
  const saved = space => space === a ? slow.promise : Promise.reject(new Error("unreadable"));
  const calls = [];
  const local = async space => {
    calls.push(space);
    return { entries: [results[0].entry], partial: space === a };
  };
  const updates = new Map();
  const done = loadQuickOpen([a,b], saved, local, (space, entries, partial) => updates.set(space, {entries,partial}));
  await new Promise(resolve => setImmediate(resolve));
  for (const space of [a,b]) assert.deepEqual(updates.get(space), { entries: [results[0].entry], partial: true });
  slow.resolve({entries: [results[1].entry]});
  await done;
  assert.equal(updates.get(a).entries.length, 2);
  assert.deepEqual(calls, [a,b]);
});

function picker(t, saved, local, openConversation) {
  class Element extends EventTarget {
    children = [];
    setAttribute(key, value) { this[key] = value; }
    removeAttribute(key) { delete this[key]; }
    append(...children) { this.children.push(...children); }
    replaceChildren() { this.children = []; }
    scrollIntoView() {}
    showModal() { this.open = true; }
    close() { this.open = false; this.dispatchEvent(new Event("close")); }
  }
  const origin = { isConnected: true, focus() { this.focused = true; } };
  globalThis.document = { activeElement: origin, documentElement: {lang: "en"}, createElement: () => new Element() };
  t.after(() => { delete globalThis.document; });
  const dialog = new Element();
  const parts = {};
  dialog.querySelector = key => parts[key] ??= new Element();
  const spaces = new Set([a,b]);
  const open = createConversationQuickOpen(dialog, {
    listConversations: saved, scanLocal: local, isOpen: w => spaces.has(w), openConversation,
  });
  const input = parts.input;
  const key = key => input.onkeydown({key, preventDefault() {}});
  return {open, key, input, list: parts["[role=listbox]"], spaces, origin, parts};
}

const tick = () => new Promise(resolve => setImmediate(resolve));
const empty = async () => ({entries: []});

test("late rows keep the chosen ID, a removed workspace never redirects Enter", async t => {
  const late = Promise.withResolvers();
  const opened = [];
  const {open,key,input,list,spaces,origin} = picker(t, async w => w === a
    ? {entries: [results[0].entry, results[2].entry]} : late.promise, empty,
    async (w, agent, resume, row) => opened.push(row.id));
  const loading = open([a,b]);
  await tick();
  key("ArrowDown");
  late.resolve({entries: [results[3].entry]});
  await loading;
  assert.equal(input["aria-activedescendant"], list.children[2].id);
  assert.equal(list.children[2]["aria-selected"], "true");
  key("Enter");
  await tick();
  spaces.delete(a);
  key("Enter");
  key("Enter");
  await tick();
  assert.deepEqual(opened, ["a-1"]);
  key("Escape");
  assert.ok(origin.focused);
});

test("DB-only rows need a direct choice even after composition and reopening", async t => {
  const late = Promise.withResolvers();
  const opened = [];
  const {open,key,input,list} = picker(t, w => w === b ? late.promise : empty(),
    async () => ({entries: [{...results[0].entry, source: {db:1}, fileKey: "stamp"}]}),
    async (w,agent,resume,row) => opened.push(row.id));
  const stale = open([b]);
  key("Escape");
  await open([a]);
  late.resolve({entries:[results[1].entry]});
  await stale;
  assert.equal(list.children.length, 1);
  assert.match(list.children[0].children[1].textContent, /Record only/);
  input.dispatchEvent(new Event("compositionstart"));
  input.value = "결제";
  key("Enter");
  input.dispatchEvent(new Event("compositionend"));
  key("Enter");
  assert.deepEqual(opened, []);
  key("ArrowUp");
  key("Enter");
  assert.deepEqual(opened, ["a-1"]);
});

test("click and repeated Enter send one manual request with the original source, failures allow retry", async t => {
  const rows = [];
  const gate = Promise.withResolvers();
  const entry = {...results[0].entry, cwd: a.path + "/sub", source: "file.jsonl", fileKey: "stamp"};
  const {open,key,list,parts} = picker(t, empty, async () => ({entries: [entry]}),
    async (w,agent,resume,row) => {
      rows.push({w,agent,resume,id:row.id,cwd:row.cwd,source:row.source,fileKey:row.fileKey,auto:!!row.automatic});
      await gate.promise;
      throw new Error("changed");
    });
  await open([a]);
  list.children[0].onclick();
  key("Enter");
  list.children[0].onclick();
  assert.deepEqual(rows, [{w:a,agent:"codex",resume:true,id:"a-1",cwd:entry.cwd,source:entry.source,fileKey:"stamp",auto:false}]);
  gate.resolve();
  await tick();
  assert.match(parts["[role=alert]"].textContent, /changed/);
  key("Enter");
  assert.equal(rows.length,2);
});

test("a Codex DB title stays searchable after saving without replacing saved metadata", async () => {
  const saved = ["a","b","c","d"].map(id => ({id, agent: id === "d" ? "claude" : "codex",
    cwd: a.path, name: id === "b" ? "Pinned" : null, pinned:true, open:true}));
  const savedTitles = Object.fromEntries(saved.map(({id}) => [id, [id === "c" ? b.path : a.path, "FileB"]]));
  let rows;
  await loadQuickOpen([a], async () => ({entries:saved}), async () => ({entries:[],savedTitles}),
    (workspace,entries) => { rows=entries.map(entry => ({workspace,entry})); });
  assert.deepEqual(matchConversations(rows,"FileB").map(r=>r.entry), [{...saved[0],name:"FileB"}]);
  assert.deepEqual(rows.slice(1).map(r=>r.entry), saved.slice(1));
});
