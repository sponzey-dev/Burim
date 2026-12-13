import assert from "node:assert/strict";
import test from "node:test";
import { createSkillSourceViewer } from "./skill-source.js";

class Dialog extends EventTarget {
  open = false;
  parts = new Map();

  querySelector(selector) {
    if (!this.parts.has(selector)) this.parts.set(selector, new EventTarget());
    return this.parts.get(selector);
  }

  showModal() {
    this.open = true;
  }

  close(value = this.returnValue) {
    this.open = false;
    this.returnValue = value;
    this.dispatchEvent(new Event("close"));
  }
}

function fixture(t, invoke) {
  const dialog = new Dialog();
  const unsaved = new Dialog();
  const conflict = new Dialog();
  const previous = globalThis.document;
  globalThis.document = {
    getElementById: (id) => ({ unsaved, "file-conflict": conflict }[id]),
  };
  t.after(() => { globalThis.document = previous; });
  const part = (id) => dialog.querySelector(`#skill-source-${id}`);
  const files = part("file");
  files.ownerDocument = { createElement: () => ({}) };
  files.replaceChildren = () => {};
  files.append = () => {};
  const viewer = createSkillSourceViewer(dialog, (command, args) => {
    if (command === "skills_source_files") {
      return Promise.resolve({ path: `${args.repository}/skills/review-notes`, files: ["SKILL.md", "guide.md"] });
    }
    return invoke(command, args);
  });
  const text = part("text");
  return { viewer, dialog, files, text, unsaved, conflict, part };
}

const context = (profile, repository, revision) => ({ profile, repository, revision });
const waitForEvents = () => new Promise(setImmediate);

test("diagnostic opens the reported companion file and positions the caret by UTF-16 line offset", async (t) => {
  const { viewer, files, text, part } = fixture(t, async (_command, args) => ({
    id: 1, path: args.path, text: "한글🌿\n\nThird line\n",
  }));
  text.focus = () => { text.focused = true; };
  text.setSelectionRange = (start, end) => { text.selection = [start, end]; };
  text.clientHeight = 40;
  const previous = globalThis.getComputedStyle;
  globalThis.getComputedStyle = () => ({ lineHeight: "20px" });
  t.after(() => { globalThis.getComputedStyle = previous; });
  await viewer.open("review-notes", context("Personal", "/personal", 0), { path: "guide.md", line: 3 });
  assert.equal(files.value, "guide.md");
  assert.deepEqual(text.selection, [6, 6]);
  assert.equal(text.scrollTop, 20);
  assert.equal(text.focused, true);
  assert.equal(part("status").textContent, "Line 3");
});

test("unavailable diagnostic file displays its path and remains closable", async (t) => {
  const { viewer, dialog, text, part } = fixture(t, async (_command, args) => {
    assert.equal(args.path, "guide.md");
    throw new Error("File is missing");
  });
  await viewer.open("review-notes", context("Personal", "/personal", 0), { path: "guide.md", line: 3 });
  assert.equal(text.hidden, true);
  assert.match(part("status").textContent, /Cannot open guide.md.*File is missing/);
  part("close").dispatchEvent(new Event("click"));
  await waitForEvents();
  assert.equal(dialog.open, false);
});

test("a response from a closed source cannot populate a later source", async (t) => {
  const responses = [];
  const { viewer, files, text } = fixture(t, (command, args) => {
    assert.equal(command, "skills_source_open");
    return new Promise((resolve) => responses.push({ ...args, resolve }));
  });
  const opening = viewer.open("review-notes", context("Work", "/work", 1));
  await waitForEvents();
  assert.equal(files.disabled, true);
  viewer.close();
  responses[0].resolve({ id: 1, path: "SKILL.md", text: "늦은 업무 본문" });
  await opening;
  assert.equal(text.value, "");

  const reopened = viewer.open("review-notes", context("Personal", "/personal", 2));
  await waitForEvents();
  assert.equal(responses[1].revision, 2);
  assert.equal(responses[1].repository, "/personal");
  responses[1].resolve({ id: 2, path: "SKILL.md", text: "개인 본문" });
  await reopened;
  assert.equal(text.value, "개인 본문");
});

test("cancel preserves the original file and edit on file change and Escape", async (t) => {
  const requests = [];
  const { viewer, dialog, files, text, unsaved } = fixture(t, async (command, args) => {
    assert.equal(command, "skills_source_open");
    requests.push(args.path);
    return { id: requests.length, path: args.path, text: args.path === "SKILL.md" ? "본문" : "안내" };
  });
  await viewer.open("review-notes", context("Personal", "/personal", 0));
  text.value = "미저장";
  text.dispatchEvent(new Event("input"));
  files.value = "guide.md";
  files.dispatchEvent(new Event("change"));
  assert.equal(unsaved.querySelector("p").textContent, "/personal/skills/review-notes/SKILL.md");
  unsaved.close("cancel");
  await waitForEvents();
  assert.equal(files.value, "SKILL.md");
  assert.equal(text.value, "미저장");

  const escape = new Event("cancel", { cancelable: true });
  dialog.dispatchEvent(escape);
  assert.ok(escape.defaultPrevented);
  unsaved.close("cancel");
  await waitForEvents();
  assert.ok(dialog.open);
  assert.equal(text.value, "미저장");

  files.value = "guide.md";
  files.dispatchEvent(new Event("change"));
  unsaved.close("discard");
  await waitForEvents();
  assert.deepEqual(requests, ["SKILL.md", "guide.md"]);
  assert.equal(text.value, "안내");
});

test("write failure and rechecked conflicts preserve input until a reviewed save succeeds", async (t) => {
  const writes = [];
  const { viewer, text, conflict, part } = fixture(t, async (command, args) => {
    if (command === "skills_source_open") return { id: 34, path: args.path, text: "처음" };
    assert.equal(command, "skills_source_save");
    writes.push(args);
    if (writes.length === 1) throw new Error("Read-only");
    if (writes.length === 2) return { event: "conflict", disk: "외부 수정" };
    if (writes.length === 3) return { event: "conflict", disk: "새 외부 수정" };
    return { event: "saved", text: args.text };
  });
  await viewer.open("review-notes", context("Personal", "/personal", 0));
  text.value = "미저장";
  text.dispatchEvent(new Event("input"));
  part("save").dispatchEvent(new Event("click"));
  await waitForEvents();
  assert.match(part("status").textContent, /Read-only/);
  assert.equal(text.value, "미저장");
  const saving = viewer.save();
  assert.equal(await viewer.save(), false);
  await waitForEvents();
  assert.equal(conflict.querySelector(".disk-version").textContent, "외부 수정");
  assert.equal(conflict.querySelector(".editor-version").textContent, "미저장");
  conflict.close("save");
  await waitForEvents();
  assert.equal(conflict.querySelector(".disk-version").textContent, "새 외부 수정");
  conflict.close("save");
  assert.equal(await saving, true);
  assert.deepEqual(writes.map(({ documentId, reviewed }) => [documentId, reviewed]), [
    [34, null], [34, null], [34, "외부 수정"], [34, "새 외부 수정"],
  ]);
  assert.equal(viewer.dirty(), false);
  assert.equal(part("status").textContent, "Saved");
});
