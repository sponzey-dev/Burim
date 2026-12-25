import assert from "node:assert/strict";
import { test } from "node:test";
import xterm from "@xterm/xterm";
import { bindCodexPromptSelection } from "./terminal-prompt.js";

test("Codex prompt selection uses the live composer and leaves the host clipboard alone", async () => {
  const terminal = new xterm.Terminal({ cols: 32, rows: 10, allowProposedApi: true });
  const textarea = new EventTarget();
  textarea.ownerDocument = { activeElement: textarea };
  Object.defineProperty(terminal, "textarea", { value: textarea });
  const sent = [];
  terminal.onData(data => sent.push(data));
  let codex = true;
  const prompt = bindCodexPromptSelection(terminal, () => codex);
  const write = data => new Promise(resolve => terminal.write(data, resolve));
  const draw = "\x1b[6;3H\x1b[1m›\x1b[0m first line\x1b[7;5Hsecond line\x1b[7;9H";
  await write("\x1b[?1049h\x1b[?1002h" + draw);
  prompt.selectAll(false);
  assert.deepEqual(sent, []);
  await write("\x1b[?1006h");
  prompt.selectAll(false);
  assert.deepEqual(sent, ["\x1b[<0;5;6M\x1b[<32;32;10M"]);
  await write("\x1b[6;32H\x1b[2m↑\x1b[0m\x1b[7;9H");
  prompt.selectAll(false);
  assert.equal(sent.length, 1);
  await write("\x1b[6;32H\x1b[0K\x1b[7;9H");
  await write("\x1b[?25l");
  prompt.selectAll(false);
  await write("\x1b[?25h");
  codex = false;
  prompt.selectAll(false);
  codex = true;
  await write("\x1b[?1049l" + draw);
  prompt.selectAll(false);
  assert.equal(sent.length, 1);
  prompt.dispose();
  terminal.dispose();
});

test("copy reads only the inverse selection at the live Codex cursor, not output or hints", async () => {
  const { promptCopyText } = await import("./terminal-prompt.js");
  const term = new xterm.Terminal({cols:40,rows:10});
  const draw = s => new Promise(r=>term.write(s,r));
  await draw("\x1b[?1049h\x1b[?1002h\x1b[7mold output\x1b[0m\x1b[5;1H\x1b[1m›\x1b[0m sample \x1b[7m한글 text\x1b[0m");
  assert.equal(promptCopyText(term),"한글 text");
  await draw("\x1b[6;3H\x1b[7m두 번째\x1b[0m");
  assert.equal(promptCopyText(term),"한글 text\n두 번째");
  await draw("\x1b[5;10H\x1b[0K\x1b[6;1H\x1b[0K\x1b[5;10H");
  assert.equal(promptCopyText(term),undefined);
  await draw("\x1b[?1049l");
  assert.equal(promptCopyText(term),undefined);
  term.dispose();
});

test("Command+C handles a Korean key layout and native copy, leaves Ctrl+C alone",async () => {
  const {bindTerminalCopy} = await import("./terminal-prompt.js");
  const element = new EventTarget(), textarea = new EventTarget();
  textarea.ownerDocument = {activeElement:textarea};
  const writes = [];
  let selected = true;
  const release = bindTerminalCopy({element,textarea,hasSelection:()=>true,getSelection:()=>"한글"},()=>selected,()=>false,s=>writes.push(s));
  const key = metaKey => element.dispatchEvent(Object.assign(new Event("keydown",{cancelable:true}),
    {code:"KeyC",key:"ㅊ",metaKey,ctrlKey:!metaKey}));
  assert.equal(key(true),false);
  assert.equal(key(false),true);
  textarea.dispatchEvent(Object.assign(new Event("copy"),{clipboardData:{setData:(_,s)=>writes.push(s)}}));
  selected=false;
  assert.equal(key(true),true);
  release();
  assert.deepEqual(writes,["한글","한글"]);
});

test("a wide Korean glyph wrapping before the Codex margin is not a newline", async () => {
  const { promptCopyText } = await import("./terminal-prompt.js");
  const term = new xterm.Terminal({cols:14,rows:10});
  await new Promise(done => term.write("\x1b[?1049h\x1b[?1002h\x1b[4;1H\x1b[1m›\x1b[0m \x1b[7m12345678한\x1b[5;3H글\x1b[6;3H새 줄\x1b[0m", done));
  assert.equal(promptCopyText(term), "12345678한글\n새 줄");
  term.dispose();
});

async function cutFixture(t) {
  const {bindTerminalCut} = await import("./terminal-prompt.js");
  const term = new xterm.Terminal({cols:44,rows:10,allowProposedApi:true});
  const element = new EventTarget(), textarea = new EventTarget();
  textarea.ownerDocument = {activeElement:textarea,hasFocus:()=>true};
  Object.defineProperties(term,{textarea:{value:textarea},element:{value:element}});
  const sent=[], writes=[], failures=[];
  term.onData(s=>sent.push(s));
  let session={};
  const release=bindTerminalCut(term,()=>session,text=>{
    const job=Promise.withResolvers();
    writes.push({...job,text});
    return job.promise;
  },error=>failures.push(error));
  t.after(()=>{release();term.dispose();});
  const draw = s=>new Promise(done=>term.write(s,done));
  const paint = text=>draw("\x1b[2J\x1b[5;1H\x1b[1m›\x1b[0m left \x1b[7m"+text+"\x1b[0m");
  await draw("\x1b[?1049h\x1b[?1002h\x1b[?1006h");
  await paint("한글");
  const key=(options={})=>element.dispatchEvent(Object.assign(new Event("keydown",{cancelable:true}),
    {code:"KeyX",key:"ㅌ",metaKey:true,...options}));
  return {key,term,paint,textarea,sent,writes,failures,release,setSession(s){session=s;}};
}

test("Command+X waits for successful clipboard write and deletes once per Codex selection",async t=>{
  const {key,sent,writes,paint,textarea}=await cutFixture(t);
  assert.equal(key(),false);
  key({repeat:true});
  key();
  assert.deepEqual(writes.map(w=>w.text),["한글"]);
  assert.deepEqual(sent,[]);
  writes[0].resolve();
  await new Promise(setImmediate);
  assert.deepEqual(sent,["\x7f"]);
  key();
  assert.equal(writes.length,1);
  await paint("hello\x1b[6;3H다음 줄");
  assert.equal(textarea.dispatchEvent(new Event("beforecut",{cancelable:true})),false);
  assert.equal(textarea.dispatchEvent(new Event("cut",{cancelable:true})),false);
  assert.equal(writes[1].text,"hello\n다음 줄");
  writes[1].resolve();
  await new Promise(setImmediate);
  assert.deepEqual(sent,["\x7f","\x7f"]);
});

test("cut ignores terminal output, hidden payloads, IME, unsupported sessions and control keys",async t=>{
  const {key,paint,term,writes,sent,setSession}=await cutFixture(t);
  for(const options of [{ctrlKey:true,metaKey:false},{altKey:true},{isComposing:true},{keyCode:229},{repeat:true}]) key(options);
  // The headless xterm has no DOM selection service.
  term.hasSelection=()=>true;
  key();
  term.hasSelection=()=>false;
  for(const text of ["","[Pasted Content 1506 chars]","[Image #1]","one\x1b[5;20Htwo"]){
    await paint(text); key();
  }
  await paint("safe");
  setSession(null);
  key();
  assert.deepEqual(writes,[]);
  assert.deepEqual(sent,[]);
});

test("cut preserves input on clipboard failure, focus or selection changes, new input, replacement and disposal",async t=>{
  const {key,paint,term,textarea,writes,sent,failures,release,setSession}=await cutFixture(t);
  key();writes[0].reject(new Error("clipboard"));
  await new Promise(setImmediate);
  assert.equal(failures.length,1);
  for(const interrupt of [()=>textarea.dispatchEvent(new Event("blur")),
    ()=>paint("changed"),()=>term.input("x",true),()=>setSession({}),()=>release()]) {
    const count=writes.length;
    key();
    assert.equal(writes.length,count+1);
    await interrupt();
    writes.at(-1).resolve();
    await new Promise(setImmediate);
  }
  assert.deepEqual(sent,["x"]);
});

test("a menu cut cannot follow a different Codex selection or switch sessions", async t => {
  const {release,paint,writes,sent,textarea,setSession} = await cutFixture(t);
  const old = release.prepare();
  await paint("changed");
  await old();
  assert.equal(writes.length,0);
  const replaced = release.prepare();
  setSession({});
  await replaced();
  assert.equal(writes.length,0);
  const current = release.prepare();
  textarea.dispatchEvent(new Event("blur")); // menu, then back to the same field
  const pending = current();
  assert.equal(writes[0].text,"changed");
  writes[0].resolve();
  await pending;
  assert.deepEqual(sent,["\x7f"]);
});

test("menu paste checks the session again and never submits raw line breaks", async () => {
  const {pasteTerminalText} = await import("./terminal-menu.js");
  const values = [];
  const term = {modes:{bracketedPasteMode:false},paste:text=>values.push(text)};
  let active = true;
  const paste = text=>pasteTerminalText(term,()=>active,async()=>text);
  await paste("한글");
  await assert.rejects(paste("cmd\n"));
  term.modes.bracketedPasteMode=true;
  await paste("draft\nline");
  const stale = paste("wrong");
  active=false;
  await stale;
  assert.deepEqual(values,["한글","draft\nline"]);
});

test("a compact Codex composer can end on the penultimate row with no footer", async () => {
  const {promptCopyText} = await import("./terminal-prompt.js");
  const term = new xterm.Terminal({cols:32,rows:10});
  const draw = s => new Promise(done => term.write(s,done));
  await draw("\x1b[?1049h\x1b[?1002h\x1b[9;1H\x1b[1m›\x1b[0m \x1b[7mtest 한글\x1b[0m");
  assert.equal(promptCopyText(term),"test 한글");
  await draw("\x1b[10;1Hfooter\x1b[9;12H");
  assert.equal(promptCopyText(term),undefined);
  term.dispose();
});
