import test from "node:test";
import assert from "node:assert/strict";
import {
  advanceAgentState, agentBuckets, agentChoice, agentEvents, agentGroupView, agentInteraction,
  createCodexStatus, inspectScreen, nextWaitingAgent, terminalState,
} from "./agent-state.js";

test("count live sessions once by current state, retaining an unread result during repaint", () => {
  const live = agentStatus => ({ agentStatus, running:()=>true, agent:{terminalId:2}, terminalId:()=>2 });
  const items = [{state:"working"}, {state:"blocked",reason:"question"}, {state:"blocked",reason:"approval"},
    {state:"done",unread:true}, {state:"unknown",unread:true}, {state:"unknown",blocked:true},
    {state:"idle",working:true}, {state:"unknown",working:true}].map(live);
  const ended = {...live({state:"working"}),running:()=>false};
  const replaced = {...live({state:"blocked"}),terminalId:()=>3};
  assert.deepEqual(agentBuckets([...items, ended, replaced, {}]), {
    working:items.slice(0,1), blocked:items.slice(1,3), done:items.slice(3,5),
  });
});

test("browsing or using a shortcut never acknowledges the active terminal", () => {
  const field = {}, item = {panel:{contains:target=>target===field}};
  assert.equal(agentInteraction(item, {target:{}}),false);
  assert.equal(agentInteraction(item, {target:field,key:"Tab",ctrlKey:true}),false);
  assert.equal(agentInteraction(item, {target:field,key:"Meta"}),false);
  assert.equal(agentInteraction(item, {target:field,key:"a"}),true);
  assert.equal(agentInteraction(item, {target:field,type:"pointerdown"}),true);
});

test("folded groups count as present and the filter reveals only groups with requests", () => {
  for (const [rows, external, waiting, folded, filter, present, visible, toggle] of [
    [0,0,0,false,false,false,false,false], [0,1,0,true,false,true,false,true],
    [2,0,2,true,false,true,false,true], [2,1,1,true,true,true,true,false],
    [2,1,0,false,true,false,false,false], [1,0,0,false,false,true,true,true],
  ]) {
    assert.deepEqual(agentGroupView(rows, external, waiting, folded, filter), {present, visible, toggle});
  }
});

test("a pending status choice cannot follow a replacement process, chat, question or closed tab", () => {
  const item = { running:()=>true, terminalId:()=>1, agent:{terminalId:1,conversation:{id:"a"}},
    agentStatus:{state:"blocked",reason:"question",request:1} };
  const items = [item];
  const choose = () => agentChoice(item, "blocked");
  const same = choose();
  item.agentStatus = {...item.agentStatus};
  assert.ok(same(items));
  assert.ok(!same([]));
  item.agentStatus.request++;
  assert.ok(!same(items));
  const chat = choose();
  item.agent.conversation.id = "b";
  assert.ok(!chat(items));
  const run = choose();
  item.agent = {...item.agent};
  assert.ok(!run(items));
  const old = choose();
  item.agentStatus.state = "unknown";
  assert.ok(!old(items));
});

const classify = (agent, lines) => inspectScreen(agent, lines).state;

test("Codex progress is independent of the visible screen and the selected terminal", () => {
  const inactive = createCodexStatus();
  const selected = createCodexStatus();
  inactive.update("state=working:app=codex");
  selected.update("state=idle:app=codex");
  const item = { agent: { name: "Codex" }, running: () => true, codexStatus: inactive };
  const working = advanceAgentState(undefined, terminalState(item), false);
  assert.equal(working.state, "working");
  assert.equal(selected.current().state, "idle");
  inactive.update("state=blocked:app=codex:kind=question:id=startup/hooks");
  assert.equal(terminalState(item).state, "blocked");
  inactive.update("state=clear:id=startup/hooks");
  assert.equal(terminalState(item).state, "working");
  inactive.update("state=done:app=claude");
  assert.equal(terminalState(item).state, "working");
  inactive.update("state=done:app=codex");
  assert.equal(advanceAgentState(working, terminalState(item), false).state, "done");
  inactive.update("state=clear");
  assert.equal(inactive.current(), undefined);
});

test("an uncertain repaint preserves the request identity, a resolved request ends it", () => {
  let previous;
  const step = (state) => {
    const next = advanceAgentState(previous, { state }, false);
    const active = agentEvents(next);
    const added = active.filter(kind => !agentEvents(previous).includes(kind));
    previous = next;
    return added;
  };
  assert.deepEqual(step("working"), []);
  assert.deepEqual(step("blocked"), ["blocked"]);
  assert.deepEqual(step("blocked"), []);
  assert.deepEqual(step("unknown"), []);
  assert.equal(previous.state, "unknown");
  assert.deepEqual(step("blocked"), []);
  assert.deepEqual(step("idle"), []);
  assert.deepEqual(step("blocked"), ["blocked"]);
  assert.deepEqual(agentEvents(undefined), []);
});

test("an unread completion survives an uncertain repaint and expires after viewing", () => {
  const working = advanceAgentState(undefined, { state: "working" }, false);
  const ready = advanceAgentState(working, { state: "idle" }, false);
  const finished = advanceAgentState(ready, { state: "idle", completed: true }, false);
  const repaint = advanceAgentState(finished, { state: "unknown" }, false);
  assert.deepEqual(agentEvents(finished), ["done"]);
  assert.deepEqual(agentEvents(repaint), ["done"]);
  assert.deepEqual(agentEvents(advanceAgentState(repaint, { state: "idle" }, true)), []);
});

test("waiting navigation excludes completions and unconfirmed requests and wraps", () => {
  const a = { agentStatus: { state: "blocked" } };
  const b = { agentStatus: { state: "blocked" } };
  const done = { agentStatus: { state: "done" } };
  const uncertain = { agentStatus: { state: "unknown", blocked: true } };
  assert.equal(nextWaitingAgent([a, done, uncertain, b], a), b);
  assert.equal(nextWaitingAgent([a, done, uncertain, b], b), a);
  assert.equal(nextWaitingAgent([a, done, uncertain, b], done), a);
  assert.equal(nextWaitingAgent([done, uncertain], done), undefined);
});

test("the active composer supersedes quoted questions and previous prompts", () => {
  assert.equal(classify("Codex", ["› 1. Yes, proceed (y)", "2. No", "Press enter to confirm or esc to cancel"]), "blocked");
  assert.equal(classify("Codex", ["Would you like to run the following command?"]), "unknown");
  assert.equal(classify("Codex", ["› 1. Yes, proceed", "Esc to cancel", "› Ask Codex", "? for shortcuts"]), "idle");
  assert.equal(classify("Codex", ["◦ Working (2s • esc to interrupt)", "› Ask Codex", "? for shortcuts"]), "working");
  assert.equal(classify("Codex", ["› esc to interrupt", "? for shortcuts"]), "idle");
  assert.equal(classify("Claude Code", ["❯ 1. Yes", "2. No", "Esc to cancel"]), "blocked");
  assert.equal(classify("Claude Code", ["Do you want to proceed?", "────", "❯", "────", "? for shortcuts"]), "idle");
  assert.equal(classify("Claude Code", ["────","❯","────","esc to interrupt"]), "working");
  assert.equal(classify("Claude Code", ["Do you want to proceed?"]), "unknown");
  assert.equal(classify(undefined, ["────","❯","────","esc to interrupt"]), "unknown");
});

test("normal completion is only unread for the observed live turn", () => {
  const codex = inspectScreen("Codex", ["› test", "• response", "Worked for 5s • 09:59", "› Ask Codex", "? for shortcuts"]);
  const claude = inspectScreen("Claude Code", ["❯ test", "⏺ response", "✻ Sautéed for 5s · done 9:59 AM", "● high · /effort", "────", "❯", "────"]);
  const working = advanceAgentState(undefined, { state: "working" }, false);
  const waiting = advanceAgentState(working, { state: "blocked" }, false);
  for (const complete of [codex, claude]) {
    assert.equal(complete.completed, true);
    assert.equal(advanceAgentState(undefined, complete, false).state, "idle");
    assert.equal(advanceAgentState(working, complete, true).state, "idle");
    const unread = advanceAgentState(working, complete, false);
    assert.equal(unread.state, "done");
    assert.equal(advanceAgentState(unread, complete, false).state, "done");
    assert.equal(advanceAgentState(unread, complete, true).state, "idle");
    assert.equal(advanceAgentState(waiting, complete, false).state, "idle");
    const readyBeforeMarker = advanceAgentState(working, { state: "idle" }, false);
    assert.equal(readyBeforeMarker.state, "idle");
    assert.equal(advanceAgentState(readyBeforeMarker, complete, false).state, "done");
  }
  const canceled = inspectScreen("Codex", ["Worked for 5s • 09:59", "› change", "✗ You canceled the request", "■ Conversation interrupted", "› Ask Codex", "? for shortcuts"]);
  assert.equal(canceled.completed, false);
  const aborted = advanceAgentState(working, canceled, false);
  assert.equal(aborted.state, "idle");
  assert.equal(advanceAgentState(aborted, codex, false).state, "idle");
});

test("Codex identifies questions and approvals, including consecutive requests in one render", () => {
  const status = createCodexStatus();
  const step = packet => {
    status.update(packet + ":app=codex");
    return status.current();
  };
  step("state=working");
  const question = step("state=blocked:kind=question");
  assert.equal(question.reason, "question");
  assert.ok(question.request);
  assert.equal(step("state=blocked:kind=question").request, question.request);
  step("state=working");
  assert.notEqual(step("state=blocked:kind=question").request, question.request);
  const approval = step("state=blocked:kind=permission");
  assert.equal(approval.reason, "approval");
  const waiting = advanceAgentState(undefined, approval, false);
  const repaint = advanceAgentState(waiting, {state:"unknown"}, false);
  assert.equal(repaint.request, approval.request);
  assert.equal(repaint.reason, "approval");
  assert.equal(advanceAgentState(repaint, step("state=idle"), false).request, undefined);
  const other = step("state=blocked:kind=other");
  assert.equal(other.state, "blocked");
  assert.equal(other.reason, undefined);
});

test("scoped Codex requests survive unrelated clears without accepting arbitrary activity", () => {
  const status = createCodexStatus();
  const step = packet => {
    status.update(packet);
    return status.current();
  };
  step("app=codex:state=working");
  for (const suffix of ["id=sample", "id=bad id:kind=question", "id=sample:kind=unknown",
    "id=sample:kind=question:id=other", "id=sample:kind=question:app=other"]) {
    assert.equal(step("app=codex:state=blocked:" + suffix).state, "working");
  }
  const first = step("app=codex:state=blocked:kind=question:id=sample");
  assert.equal(first.reason, "question");
  step("app=codex:state=blocked:kind=permission:id=two");
  step("app=other:state=clear:id=two");
  assert.equal(step("state=clear:id=sample").reason, "approval");
  assert.equal(step("state=clear:id=two").state, "working");
  step("app=codex:state=blocked:kind=question:id=three");
  assert.equal(step("app=codex:state=done").state, "idle");
  status.reset();
  assert.equal(status.current(), undefined);
});

test("a live Codex answer panel can supersede working, quoted questions and menus cannot", () => {
  const codexStatus = createCodexStatus();
  codexStatus.update("app=codex:state=working");
  const inspect = lines => terminalState({
    agent: { name: "Codex" }, running: () => true, codexStatus,
    terminal: { rows: lines.length, buffer: { active: { baseY: 0, getLine: i => ({ translateToString: () => lines[i] }) } } },
  });
  const panel = ["Question 1/1 (1 unanswered)", "Which route?", "› 1. First", "2. Second",
    "tab to add notes | enter to submit answer | esc to interrupt"];
  assert.equal(inspect(panel).reason, "question");
  assert.equal(inspect([...panel.slice(0,-1), "────", "› Add notes", "────", "esc to clear notes | enter to submit answer"]).reason, "question");
  assert.equal(inspect(["Would you like to run the following command?", "› 1. Yes, proceed (y)", "Press enter to confirm or esc to cancel"]).reason, "approval");
  assert.equal(inspect([...panel, "› Ask Codex", "? for shortcuts"]).state, "working");
  assert.equal(inspect(["Which route?"]).state, "working");
  assert.equal(inspect(["Select a model", "› 1. First", "Enter to select, Esc to cancel"]).state, "working");
  assert.notEqual(inspectScreen("Codex", ["Select a model", "› 1. First", "Enter to select, Esc to cancel"]).state, "blocked");
});

const queue = ["• Waiting for user confirmation. (15m 1s)", "• Queued follow-up inputs",
  "? 1 question · 13s", "⇧← to answer", "─────────"];

test("Codex recognizes the compact question control, not a quote, timer or progress alone", () => {
  const inspect = lines => inspectScreen("Codex",lines);
  assert.equal(inspect(queue).reason,"question");
  assert.equal(inspect(["? 2 questions · 1m 3s","⇧← to answer"]).reason,"question");
  for(const lines of [queue.slice(0,3),queue.slice(3),queue.map(s=>"> "+s),
    ["? 0 questions","⇧← to answer"],["Waiting for user confirmation."],
    [...queue.slice(1,4),"This is an example.","› Ask Codex","? for shortcuts"]]) {
    assert.notEqual(inspect(lines).state,"blocked");
  }
  assert.equal(inspect([...queue,"› 1. Yes, proceed (y)", "Press enter to confirm or esc to cancel"]).reason,"approval");
  assert.notEqual(inspectScreen("Claude Code",queue).state,"blocked");
});

test("a queued question expires on removal or resolution, never on an elapsed time update", () => {
  const codexStatus = createCodexStatus();
  const item = { agent:{name:"Codex",terminalId:7}, running:()=>true, terminalId:()=>7, codexStatus };
  const read = lines => {
    item.terminal={rows:lines.length,buffer:{active:{baseY:0,getLine:i=>({translateToString:()=>lines[i]})}}};
    item.agentStatus=advanceAgentState(item.agentStatus,terminalState(item),false);
    return item.agentStatus;
  };
  const full=[...queue,"› Ask Codex","─────────","gpt-model · context"];
  codexStatus.update("app=codex:state=working");
  const first=read(full);
  assert.equal(first.reason,"question");
  const valid=agentChoice(item,"blocked");
  assert.equal(read(full.map(line=>line.replace("13s","2m 1s"))).request,first.request);
  assert.ok(valid([item]));
  assert.equal(read(["• Working"]).state,"working");
  assert.equal(agentBuckets([item]).blocked.length,0);
  assert.notEqual(read(queue).request,first.request);
  assert.ok(!valid([item]));
  codexStatus.update("state=clear");
  assert.deepEqual(agentEvents(read(queue)),[]);
  read([]);
  assert.equal(read(queue).reason,"question");
  assert.deepEqual(agentEvents(read(["unrelated output"])),[]);
  assert.equal(read(queue).reason,"question");
  codexStatus.update("app=codex:state=blocked:kind=permission:id=permit");
  assert.equal(read(queue).reason,"approval");
  codexStatus.update("app=codex:state=done");
  assert.notEqual(read(queue).state,"blocked");
});

test("a resolved request cannot be re-announced by the old panel before it repaints", () => {
  const codexStatus = createCodexStatus();
  let lines = ["Question 1/1 (1 unanswered)", "Which route?", "› 1. First",
    "tab to add notes | enter to submit answer | esc to interrupt"];
  const item = { agent: {name: "Codex"}, running: () => true, codexStatus,
    terminal: { rows: 4, buffer: { active: { baseY: 0, getLine: i => ({translateToString: () => lines[i]}) } } } };
  codexStatus.update("app=codex:state=blocked:kind=question");
  assert.equal(terminalState(item).reason, "question");
  codexStatus.update("app=codex:state=working");
  assert.equal(terminalState(item).state, "working");
  assert.equal(terminalState(item).state, "working");
  const panel = lines;
  lines = ["", "• Working", "› Ask Codex", "? for shortcuts"];
  assert.equal(terminalState(item).state, "working");
  lines = panel;
  assert.equal(terminalState(item).reason, "question");
});

test("explicit clear expires the notification even when the screen has not repainted", () => {
  const status = createCodexStatus();
  status.update("app=codex:state=blocked:kind=question");
  const pending = advanceAgentState(undefined, status.current(), false);
  status.update("state=clear");
  const observation = status.fromScreen({state:"unknown"}, status.current());
  assert.deepEqual(agentEvents(advanceAgentState(pending, observation, false)), []);
});

test("wait time follows one request through uncertain scans, confirmation and retirement", () => {
  const question = {state:"blocked",reason:"question"};
  const first = advanceAgentState(undefined, question, true, 11);
  assert.equal(first.waitSince,11);
  const gap = advanceAgentState(first,{state:"unknown"},false,12);
  const confirmed = advanceAgentState(gap,{...question,request:1},false,13);
  assert.equal(confirmed.waitSince,11);
  const next = advanceAgentState(confirmed,{...question,request:2},false,14);
  assert.equal(next.waitSince,14);
  const end = advanceAgentState(next,{state:"unknown",resolved:true},false,15);
  assert.equal(end.waitSince,undefined);
  assert.equal(advanceAgentState(end,question,false,16).waitSince,16);
});

test("temporary folding hides local and external agents but filters still reveal matching rows", () => {
  for (const folded of [false, true]) {
    const view = (all, filter, waiting = 1) => agentGroupView(2, 1, waiting, folded, filter, all);
    assert.deepEqual(view(true, false), {present:true, visible:false, toggle:false});
    assert.deepEqual(view(true, true), {present:true, visible:true, toggle:false});
    assert.equal(view(true, true, 0).visible, false);
    assert.equal(view(true, false).visible, false);
    assert.deepEqual(view(false, false), {present:true, visible:!folded, toggle:true});
  }
  assert.deepEqual(agentGroupView(0, 1, 0, false, false, true), {present:true, visible:false, toggle:false});
});
