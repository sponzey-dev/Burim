import assert from "node:assert/strict";
import test from "node:test";
import { createSkillDiagnostics } from "./skill-diagnostics.js";
import { setLocale } from "./i18n.js";

class Element extends EventTarget {
  children = [];
  ownerDocument = { createElement: () => new Element() };
  append(...items) { this.children.push(...items); }
  replaceChildren(...items) { this.children = items; }
  click() { this.dispatchEvent(new Event("click")); }
  toggleAttribute(name, active) { this[name] = active; }
}

function fixture(invoke) {
  const parts = new Map();
  const part = (id) => {
    if (!parts.has(id)) parts.set(id, new Element());
    return parts.get(id);
  };
  const dialog = Object.assign(new Element(), {
    open: false,
    querySelector: (selector) => part(selector.slice("#skill-diagnostics-".length)),
    showModal() { this.open = true; },
    close() { this.open = false; },
  });
  const opens = [];
  const diagnostics = createSkillDiagnostics(dialog, invoke);
  const open = (name, scope) => diagnostics.openSource(name, scope, (...args) => opens.push(args));
  return { diagnostics, open, part, opens };
}

const personal = { profile: "Personal", repository: "/personal", revision: 1 };
const work = { profile: "Work", repository: "/work", revision: 2 };
const skipped = {
  path: "asset.bin", line: null, risk: "Low", category: "Skipped", message: "Unreadable, binary or size limit",
};
const missing = {
  path: "SKILL.md", line: 7, risk: "Low", category: "Reference", message: "Check missing reference references/missing.md",
};
const result = (scope, ...findings) => ({ path: `${scope.repository}/skills/guide`, risk: "Low", findings });
const tick = () => new Promise(setImmediate);

test("shows location, skipped reason and disk recheck for the same source", async () => {
  let checks = 0;
  const { open, part, opens } = fixture(async (command, args) => {
    assert.equal(command, "skills_source_diagnostics");
    assert.deepEqual(args, { name: "guide", repository: "/personal", revision: 1 });
    return ++checks === 1 ? result(personal, missing, skipped) : result(personal, skipped);
  });
  await open("guide", personal);
  const list = part("results");
  const [reference, binary] = list.children;
  const [link, message] = reference.children;
  assert.equal(link.textContent, "SKILL.md · line 7");
  assert.match(message.textContent, /Reference.*missing reference/);
  link.click();
  assert.deepEqual(opens, [["guide", personal, { path: "SKILL.md", line: 7 }]]);
  assert.match(binary.children.at(-1).textContent, /Skipped.*binary/);
  assert.equal(binary.children[0].textContent, "asset.bin");
  part("recheck").click();
  await tick();
  assert.equal(checks, 2);
  assert.equal(list.children.length, 1);
});

test("profile change drops old results and findings, and retry surfaces a read error", async () => {
  const requests = [];
  const { diagnostics, open, part, opens } = fixture((_command, args) => new Promise((resolve, reject) => {
    requests.push({ args, resolve, reject });
  }));
  const first = open("guide", personal);
  requests[0].resolve(result(personal, missing));
  await first;
  const previousFinding = part("results").children[0].children[0];
  part("recheck").click();
  diagnostics.leave(null);
  const current = open("guide", work);
  requests[2].resolve(result(work));
  await current;
  requests[1].resolve(result(personal, missing));
  await tick();
  previousFinding.click();
  assert.equal(opens.length, 0);
  assert.match(part("context").textContent, /^Work · \/work\/skills\/guide$/);
  assert.equal(part("status").textContent, "No findings.");
  part("recheck").click();
  requests[3].reject(new Error("Cannot inspect /work/skills/guide. No such file."));
  await tick();
  assert.match(part("status").textContent, /Cannot inspect.*No such file/);
  assert.equal(part("recheck").disabled, false);
});

test("live language changes translate nested errors in an open global installation report", async () => {
  const target = "/tmp/한글/{detail}";
  const { diagnostics, part } = fixture(async () => ({
    installation_path: target,
    destination: null,
    report: { Err: { key: "error.skill_inspect", args: {
      path: target, detail: { key: "error.link_missing" },
    } } },
  }));
  globalThis.document = Object.assign(new EventTarget(), {
    documentElement: {},
    querySelectorAll: (selector) => selector === "[data-i18n-bound]"
      ? ["context", "status"].map(part).filter((element) => element["data-i18n-bound"])
      : [],
  });
  try {
    await diagnostics.openInstallation({ id: null, name: "guide", targetPath: "/tmp/한글" }, "skills.global", "Codex");
    assert.match(part("context").textContent, /^Global · Codex/);
    assert.match(part("status").textContent, /Cannot inspect.*Link destination is missing/);
    setLocale("ko");
    assert.match(part("context").textContent, /^전역 · Codex/);
    assert.match(part("status").textContent, /경로를 검사할 수 없습니다.*링크의 대상이 없습니다/);
    assert.ok(part("status").textContent.includes(target));
    setLocale("en");
    assert.match(part("status").textContent, /Cannot inspect.*Link destination is missing/);
  } finally {
    setLocale("en");
    delete globalThis.document;
  }
});
