import { test } from "node:test";
import assert from "node:assert/strict";
import { projectLanguage, position, offset, languageSession } from "./language-server.js";

test("only supported source documents start a project server on demand", () => {
  assert.equal(projectLanguage("src/A.py"), "python");
  assert.equal(projectLanguage("b.TSX"), "typescriptreact");
  assert.equal(projectLanguage("lib/x.mjs"), "javascript");
  assert.equal(projectLanguage("page.html"), undefined);
  const text = "한글🙂foo\n다음";
  assert.deepEqual(position(text, 5), { line: 0, character: 5 });
  assert.equal(offset(text, { line: 0, character: 3 }), null);
  assert.equal(offset(text, { line: 1, character: 3 }), null);
  assert.equal(offset(text, { line: 1, character: 1 }), 9);
});

function fixture(id, text = "한글🙂name") {
  return {
    id, uri: "file:///api/" + id + ".py", text, languageId: "python",
    diagnostics(d) { this.marks = d; }, status(state) { this.state = state; },
  };
}
const tick = () => new Promise(r => setImmediate(r));

test("first definition and edits share initialization, sync latest draft and drop stale replies", async () => {
  const wire = [];
  let starts = 0, closes = 0, receive;
  const session = languageSession("python", async (_, onMessage) => {
    receive = onMessage;
    starts++;
    return { root: "file:///api/", send: packet => wire.push(packet), close() { closes++; } };
  });
  const a = fixture(1), b = fixture(2);
  session.attach(a);
  session.attach(b);
  assert.equal(starts, 0);
  const early = session.request(a, "definition", 2);
  session.change(a, "변경", true);
  session.change(b, "b", true);
  await tick();
  assert.equal(starts, 1);
  receive({ id: wire[0].id, result: { capabilities: { definitionProvider: true, completionProvider: {} } } });
  assert.equal(await early, null);
  await tick();
  assert.deepEqual(wire.filter(p => p.method.endsWith("didOpen")).map(p => p.params.textDocument.text), ["변경", "b"]);
  const old = session.request(a, "completion", 0);
  const latest = session.request(a, "completion", 1);
  await tick();
  const [first, next] = wire.slice(-2);
  receive({ id: next.id, result: ["new"] });
  receive({ id: first.id, result: ["old"] });
  assert.deepEqual(await Promise.all([old, latest]), [null, ["new"]]);
  const version = a.version;
  session.change(a, "next", true);
  session.save(a);
  const notify = version => receive({method:"textDocument/publishDiagnostics",
    params:{uri:a.uri,version,diagnostics:[1]}});
  notify(version);
  notify(undefined);
  assert.deepEqual(a.marks, []);
  notify(a.version);
  assert.deepEqual(a.marks, [1]);
  session.detach(b);
  await tick();
  assert.deepEqual(wire.slice(-3).map(p=>p.method),["textDocument/didChange","textDocument/didSave","textDocument/didClose"]);
  receive(null);
  assert.deepEqual(a.marks, []);
  assert.equal(a.state, "stopped");
  assert.equal(closes, 1);
  session.detach(a);
});

test("unavailable servers do not loop or discard text; retry opens the new version", async () => {
  let starts = 0;
  const session = languageSession("python", async (_, receive) => {
    starts++;
    if (starts === 1) throw "missing";
    return { root: "file:///api/", send: p => {
      if (p.method === "initialize") receive({id:p.id, result:{capabilities:{definitionProvider:true, completionProvider:{}}}});
    }, close() {} };
  });
  const doc = fixture(1);
  session.attach(doc);
  session.change(doc, "first", true);
  await tick();
  assert.equal(doc.state, "missing");
  session.change(doc, "second", true);
  assert.equal(starts, 1);
  assert.ok(await session.retry(doc));
  assert.equal(doc.text, "second");
  assert.equal(doc.state, "ready");
  session.detach(doc);
});

test("completion offers plain current-document edits and rejects invalid ranges", async () => {
  const { completionItems } = await import("./editor-language.js");
  const text = "한글🙂.al";
  const result = completionItems([
    { label: "alpha" },
    { label: "bad", textEdit: { range: { start: {line:0,character:3}, end: {line:0,character:7} }, newText:"x" } },
    { label: "sideEffect", command: { command: "external" } },
    { label: "imports", additionalTextEdits: [{}] },
  ], text, text.length, 5);
  assert.deepEqual(result, [{label:"alpha",start:5,end:7,text:"alpha"}]);
});

test("closing during startup, reopening, and a late reply from an earlier server", async () => {
  const launches = [], wire = [];
  let closes = 0;
  const client = languageSession("python", (_, receive) => new Promise(resolve => {
    launches.push({receive, ready: () => resolve({
      root:"file:///api/", send: p => wire.push(p), close: () => closes++,
    })});
  }));
  const first = fixture(1), next = {...fixture(2), uri:first.uri};
  client.attach(first);
  const old = client.request(first, "definition", 1);
  client.detach(first);
  client.attach(next);
  const active = client.request(next, "definition", 1);
  launches[1].ready();
  launches[0].ready();
  await tick();
  assert.equal(await old, null);
  assert.equal(closes, 1);
  launches[1].receive({id:wire[0].id,result:{capabilities:{}}});
  assert.equal(await active,null);
  assert.equal(next.state,"failed");
  const retry = client.retry(next);
  launches[2].ready();
  await tick();
  launches[2].receive({id:wire.at(-1).id,result:{capabilities:{definitionProvider:true,completionProvider:{}}}});
  assert.ok(await retry);
  launches[1].receive(null);
  client.detach(first);
  client.change(next, "new", true);
  await tick();
  assert.equal(next.state,"ready");
  assert.equal(wire.at(-1).method, "textDocument/didChange");
  client.detach(next);
  assert.equal(closes,3);
});

test("a pending definition does not survive editing and undo during initialization", async () => {
  let receive;
  const wire = [];
  const session = languageSession("python", async (_, deliver) => {
    receive = deliver;
    return {root:"file:///api/",send:packet=>wire.push(packet),close(){}};
  });
  const doc = fixture(1, "old");
  session.attach(doc);
  const request = session.request(doc, "definition", 1);
  session.change(doc, "edit", true);
  session.change(doc, "old", true);
  await tick();
  receive({id:wire[0].id,result:{capabilities:{definitionProvider:true,completionProvider:{}}}});
  await tick();
  const last = wire.at(-1);
  if (last.id) receive({id:last.id,result:[{}]});
  assert.equal(await request,null);
  session.detach(doc);
});

test("a malformed completion cannot replace the expression before the typed word", async () => {
  const { completionItems } = await import("./editor-language.js");
  const range = { start:{line:0,character:0}, end:{line:0,character:8} };
  assert.deepEqual(completionItems([{label:"alpha",textEdit:{range,newText:"alpha"}}],"model.al",8,6),[]);
});

test("an old unversioned TypeScript reply cannot mark the newer document", async () => {
  let receive;
  const wire = [];
  const doc = {...fixture(1,"first"),uri:"file:///api/case.ts",languageId:"typescript"};
  const session = languageSession("typescript", async (_, deliver) => {
    receive = deliver;
    return {root:"file:///api/",send(packet){
      if (packet.method === "initialize") receive({id:packet.id,result:{capabilities:{definitionProvider:true,completionProvider:{}}}});
      else wire.push(packet);
    },close(){}};
  });
  session.attach(doc);
  await session.retry(doc);
  const pause = () => new Promise(resolve=>setTimeout(resolve,340));
  await pause();
  const old = wire.filter(p=>p.method === "workspace/executeCommand");
  assert.equal(old.length,2);
  session.change(doc,"next",true);
  for (const {id} of old) receive({id,result:{body:[{category:"error",message:"old"}]}});
  await tick();
  assert.deepEqual(doc.marks,[]);
  await pause();
  const requests = wire.slice(-2);
  const body = [{category:"error",message:"new",startLocation:{line:1,offset:1},endLocation:{line:1,offset:3}}];
  receive({id:requests[1].id,result:{body}});
  receive({id:requests[0].id,result:{body:[]}});
  await tick();
  assert.deepEqual(doc.marks,[{severity:1,message:"new",range:{start:{line:0,character:0},end:{line:0,character:2}}}]);
  session.detach(doc);
});
