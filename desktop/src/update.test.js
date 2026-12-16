import assert from "node:assert/strict";
import test from "node:test";
import { createUpdateMonitor, createUpdatePanel } from "./update.js";

function deferred() {
  let resolve;
  let reject;
  const promise = new Promise((success, failure) => {
    resolve = success;
    reject = failure;
  });
  return { promise, resolve, reject };
}

function fixture(invoke) {
  globalThis.document ??= Object.assign(new EventTarget(), { documentElement: { lang: "en" } });
  const elements = new Map();
  const section = new EventTarget();
  const panel = {
    isConnected: true,
    querySelectorAll: () => [],
    cloneNode() { return this; },
    querySelector(selector) {
      if (!elements.has(selector)) {
        const element = Object.assign(new EventTarget(), {
          disabled: false,
          removeAttribute(name) { delete this[name]; },
          closest: () => section,
        });
        elements.set(selector, element);
      }
      return elements.get(selector);
    },
  };
  const item = createUpdatePanel(
    { content: { firstElementChild: panel } }, invoke, () => invoke("update_check"),
  );
  return {
    item,
    panel,
    elements,
    close() {
      panel.isConnected = false;
      item.dispose();
    },
  };
}

const flush = () => new Promise(resolve => setImmediate(resolve));

const available = {
  status: "available",
  version: "0.0.4",
  tag: "v0.0.4",
  notes: "## English\n\n- Update checks",
  url: "https://github.com/sponzey-dev/Burim/releases/tag/v0.0.4",
};

test("separates an offline check from a successful retry and reports a browser-open failure", async (context) => {
  const initial = deferred();
  const retry = deferred();
  const requests = [initial, retry];
  const calls = [];
  const screen = fixture((command, args) => {
    calls.push([command, args]);
    if (command === "about_info") return Promise.resolve({ version: "0.0.3" });
    if (command === "update_check") return requests.shift().promise;
    return Promise.reject({ key: "about.open_failed" });
  });
  context.after(screen.close);
  screen.item.start();
  initial.reject(new Error("offline"));
  await flush();
  assert.match(screen.elements.get("#installed-version").textContent, /0\.0\.3/);
  assert.match(screen.elements.get("#update-status").textContent, /Could not check/);
  assert.equal(screen.elements.get("#release-link").hidden, true);

  const retryButton = screen.elements.get("#retry-update");
  retryButton.dispatchEvent(new Event("click"));
  retryButton.dispatchEvent(new Event("click"));
  assert.equal(calls.filter(([command]) => command === "update_check").length, 2);
  retry.resolve(available);
  await flush();
  assert.match(screen.elements.get("#download-version").textContent, /0\.0\.4/);
  assert.equal(screen.elements.get("#release-notes").textContent, "• Update checks");
  const link = screen.elements.get("#release-link");
  assert.equal(link.href, available.url);
  link.dispatchEvent(new Event("click", { cancelable: true }));
  await flush();
  assert.deepEqual(calls.at(-1), ["update_open_release", { tag: "v0.0.4" }]);
  assert.match(screen.elements.get("#update-error").textContent, /Could not open/);
});

test("a closed tab ignores a late response and the reopened tab uses its own result", async (context) => {
  const late = deferred();
  const initial = fixture(command => command === "update_check"
    ? late.promise : Promise.resolve({ version: "0.0.3" }));
  initial.item.start();
  initial.close();
  const reopened = fixture(command => Promise.resolve(command === "update_check"
    ? { status: "no_download" } : { version: "0.0.3" }));
  context.after(reopened.close);
  reopened.item.start();
  late.resolve(available);
  await flush();
  assert.equal(initial.elements.get("#release-link").href, undefined);
  assert.equal(reopened.elements.get("#release-link").hidden, true);
  assert.match(reopened.elements.get("#update-status").textContent, /download is unavailable/);
});

function fakeTime() {
  let time = 0;
  let next;
  return {
    Date: { now: () => time },
    setTimeout(callback, delay) {
      next = { callback, at: time + delay };
      return next;
    },
    clearTimeout(timer) {
      if (next === timer) next = undefined;
    },
    advance(ms, run = true) {
      time += ms;
      if (run && next && next.at <= time) {
        const { callback } = next;
        next = undefined;
        callback();
      }
    },
  };
}

test("checks at app start and after thirty minutes, sharing a pending check with the tab", async () => {
  const timers = fakeTime();
  const first = deferred();
  const results = [];
  let calls = 0;
  const monitor = createUpdateMonitor(() => {
    calls++;
    return calls === 1 ? first.promise : Promise.resolve({ status: "current" });
  }, release => results.push(release), timers);

  const auto = monitor.checkWhenDue();
  const manual = monitor.check();
  first.resolve(available);
  await Promise.all([auto, manual]);
  assert.equal(calls, 1);
  assert.deepEqual(results, [available]);
  assert.equal(monitor.available, available);

  timers.advance(30 * 60 * 1000 - 1);
  await flush();
  assert.equal(calls, 1);
  timers.advance(1);
  await flush();
  assert.equal(calls, 2);
  assert.deepEqual(results, [available, undefined]);
  assert.equal(monitor.available, undefined);
});

test("keeps an available release on a temporary error and checks once when resumed overdue", async () => {
  const timers = fakeTime();
  const results = [];
  let calls = 0;
  const monitor = createUpdateMonitor(async () => {
    calls++;
    if (calls === 2) throw new Error("offline");
    return available;
  }, release => results.push(release), timers);

  await monitor.checkWhenDue();
  timers.advance(30 * 60 * 1000);
  await flush();
  assert.equal(calls, 2);
  assert.deepEqual(results, [available]);
  assert.equal(monitor.available, available);

  timers.advance(45 * 60 * 1000, false);
  await Promise.all([monitor.checkWhenDue(), monitor.checkWhenDue()]);
  assert.equal(calls, 3);
  timers.advance(0);
  await flush();
  assert.equal(calls, 3);
});

test("uses the confirmed release when the sidebar icon opens the update tab", async (context) => {
  const calls = [];
  const screen = fixture(command => {
    calls.push(command);
    return Promise.resolve({ version: "0.0.3" });
  });
  context.after(screen.close);
  screen.item.start(available);
  await flush();
  assert.deepEqual(calls, ["about_info"]);
  assert.match(screen.elements.get("#download-version").textContent, /0\.0\.4/);
  assert.equal(screen.elements.get("#release-link").href, available.url);
});
