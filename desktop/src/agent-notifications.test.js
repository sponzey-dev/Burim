import assert from "node:assert/strict";
import test from "node:test";
import { createAgentNotifications } from "./agent-notifications.js";
import { advanceAgentState, createCodexStatus, inspectScreen } from "./agent-state.js";

test("notification snapshots preserve event identity, scope, settings, and waiting count", () => {
  const controls = new Map();
  const element = id => {
    if (!controls.has(id)) controls.set(id, { showModal() { this.open = true; } });
    return controls.get(id);
  };
  const writes = [];
  let saved = null;
  let fail = false;
  const storage = {
    getItem: () => saved,
    setItem(_key, value) {
      if (fail) throw new Error("test storage failure");
      saved = value;
    },
  };
  const document = { hasFocus: () => false };
  const previousDocument = globalThis.document;
  const previousStorage = Object.getOwnPropertyDescriptor(globalThis, "localStorage");
  globalThis.document = document;
  Object.defineProperty(globalThis, "localStorage", { value: storage, configurable: true });
  const invoke = async (command, args) => {
    if (command === "publish_agent_notifications") writes.push(args.snapshot);
  };
  try {
    const notifications = createAgentNotifications(invoke, element, assert.fail);
    const blocked = { blocked: true, state: "blocked" };
    const done = { unread: true, state: "done" };
    const a = {
      workspace: { id: 1, name: "api", path: "/private/client-a/api", sidebarPath: { textContent: "client-a" } },
      item: { name: () => "Terminal 2", agentStatus: blocked, agent: { name: "Codex", pid: 1 } },
    };
    const b = {
      workspace: { id: 2, name: "api", path: "/private/client-b/api", sidebarPath: { textContent: "client-b" } },
      item: { name: () => "Terminal 1", agentStatus: done, agent: { name: "Claude Code", pid: 2 } },
    };
    notifications.sync([a, b], 1);
    const [first, second] = writes[0].events;
    assert.equal(first.kind, "blocked");
    assert.equal(second.kind, "done");
    assert.equal(first.title, "client-a/api · Codex · Terminal 2");
    assert.equal(second.title, "client-b/api · Claude Code · Terminal 1");
    assert.equal(notifications.get(first.id).item, a.item);
    assert.equal(notifications.get(second.id).item, b.item);
    assert.equal(writes[0].waiting, 1);
    a.item.agentStatus = { ...blocked, state: "unknown" };
    notifications.sync([a, b], 0);
    a.item.agentStatus = blocked;
    notifications.sync([a, b], 1);
    assert.deepEqual(writes.slice(1).map(snapshot => snapshot.events), [[first, second], [first, second]]);

    a.item.agent = { name: "Codex", pid: 3 };
    notifications.sync([a, b], 1);
    assert.equal(notifications.get(first.id), undefined);
    assert.equal(writes.at(-1).events.length, 2);
    assert.notEqual(writes.at(-1).events[0].id, first.id);
    assert.equal(writes.at(-1).events[1].id, second.id);

    a.item.agentStatus = { ...blocked, reason: "question" };
    notifications.sync([a, b], 1);
    const panel = writes.at(-1).events[0];
    a.item.agentStatus = { ...blocked, reason: "question", request: 1 };
    notifications.sync([a, b], 1);
    assert.equal(writes.at(-1).events[0].id, panel.id);
    const question = writes.at(-1).events[0];
    assert.equal(question.body, "An answer is needed.");
    notifications.sync([a, b], 1, true);
    assert.equal(writes.at(-1).events[0].id, question.id);
    a.item.agentStatus = { ...blocked, reason: "question", request: 2 };
    notifications.sync([a, b], 1);
    assert.notEqual(writes.at(-1).events[0].id, question.id);
    a.item.agentStatus = { ...blocked, reason: "approval", request: 3 };
    notifications.sync([a, b], 1);
    const approval = writes.at(-1).events[0];
    assert.equal(approval.kind, "blocked");
    assert.equal(approval.body, "Approval is needed.");
    assert.equal(notifications.get(question.id), undefined);
    assert.notEqual(approval.id, question.id);
    assert.equal(writes.at(-1).waiting, 1);
    notifications.settings();
    const input = element("notify-done");
    assert.equal(input.checked, true);
    fail = true;
    input.checked = false;
    input.onchange();
    assert.deepEqual(writes.at(-1).events.map(event => event.kind), ["blocked", "done"]);
    assert.equal(input.checked, true);
    assert.equal(element("notify-save-error").hidden, false);
    fail = false;
    input.checked = false;
    input.onchange();
    assert.deepEqual(writes.at(-1).events.map(event => event.kind), ["blocked"]);
    const reopened = createAgentNotifications(invoke, element, assert.fail);
    reopened.settings();
    assert.equal(input.checked, false);
    assert.equal(element("notify-blocked").checked, true);
    reopened.sync([a, b], 1);
    assert.equal(writes.at(-1).events.length, 1);
    assert.equal(writes.at(-1).events[0].title, first.title);

    const waitingOption = element("notify-blocked");
    waitingOption.checked = false;
    waitingOption.onchange();
    assert.deepEqual(writes.at(-1).events, []);
    assert.equal(writes.at(-1).waiting, 1);
    const disabled = createAgentNotifications(invoke, element, assert.fail);
    disabled.settings();
    assert.equal(waitingOption.checked, false);
    disabled.sync([a], 1);
    assert.deepEqual(writes.at(-1).events, []);
    waitingOption.checked = true;
    waitingOption.onchange();
    assert.deepEqual(writes.at(-1).events, []);
    a.item.agentStatus = { state: "working" };
    disabled.sync([a], 0);
    a.item.agentStatus = blocked;
    disabled.sync([a], 1);
    assert.deepEqual(writes.at(-1).events.map(event => event.kind), ["blocked"]);
    reopened.sync([], 0);
    assert.deepEqual(writes.at(-1).live, []);
    assert.equal(writes.at(-1).waiting, 0);
    const codex = createCodexStatus();
    const paint = lines => {
      a.item.agentStatus = advanceAgentState(a.item.agentStatus, codex.fromScreen(inspectScreen("Codex",lines)), false);
      notifications.sync([a],Number(a.item.agentStatus.state === "blocked"));
      return writes.at(-1);
    };
    const questionAt = seconds => paint(["? 1 question · " + seconds + "s","⇧← to answer"]);
    const queued = questionAt(13);
    assert.equal(queued.events[0].body,"An answer is needed.");
    assert.equal(questionAt(32),queued);
    assert.deepEqual(paint([]).events,[]);
    assert.equal(writes.at(-1).waiting,0);
    assert.equal(notifications.get(queued.events[0].id),undefined);
    assert.notEqual(questionAt(1).events[0].id,queued.events[0].id);
  } finally {
    globalThis.document = previousDocument;
    if (previousStorage) Object.defineProperty(globalThis, "localStorage", previousStorage);
    else delete globalThis.localStorage;
  }
});
