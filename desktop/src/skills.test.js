import assert from "node:assert/strict";
import test from "node:test";
import { createSkillsPanel } from "./skills.js";
import { setLocale } from "./i18n.js";

class Element extends EventTarget {
  children = [];
  value = "";
  textContent = "";
  attributes = {};
  opened = false;
  className = "";
  classList = { add: (...names) => { this.className += " " + names.join(" "); } };
  prepend(...items) { this.children.unshift(...items); }
  append(...items) { this.children.push(...items); }
  replaceChildren(...items) { this.children = items; }
  setAttribute(name, value) { this.attributes[name] = value; }
  toggleAttribute(name, enabled) {
    if (enabled) this.attributes[name] = "";
    else delete this.attributes[name];
  }
  get firstElementChild() { return this.children[0]; }
  add(option) { this.value ||= option.value; }
  focus() {}
  matches(selector) { return selector === ":popover-open" && this.opened; }
  showPopover() { this.changePopover("open"); }
  hidePopover() { this.changePopover("closed"); }
  changePopover(newState) {
    this.opened = newState === "open";
    this.dispatchEvent(Object.assign(new Event("beforetoggle"), { newState }));
  }
  getBoundingClientRect() { return { right: 10, bottom: 10, top: 0, width: 10, height: 10 }; }
  style = {};
  querySelector(selector) {
    if (selector === ":popover-open") return this.querySelectorAll("div").find((node) => node.opened);
    if (selector === "button:not(:disabled)") return this.querySelectorAll("button").find((node) => !node.disabled);
    return new Element();
  }
  querySelectorAll(tag) {
    const attribute = /^\[([\w-]+)\]$/.exec(tag)?.[1];
    return this.children.flatMap((item) => [
      ...(item.tag === tag || attribute && attribute in item.attributes ? [item] : []),
      ...item.querySelectorAll(tag),
    ]);
  }
}

test("an uninstalled row groups both modes and a refresh closes the obsolete menu", async () => {
  const events = new EventTarget();
  globalThis.document = Object.assign(events, {
    createElement: (tag) => Object.assign(new Element(), { tag }),
  });
  globalThis.innerWidth = 620;
  globalThis.innerHeight = 420;
  globalThis.Option = class { constructor(_label, value) { this.value = value; } };
  globalThis.window = Object.assign(new EventTarget(), { __TAURI_INTERNALS__: {
    async invoke(command) {
      if (command === "skills_repository") return { path: { Ok: "/library" }, profile: "personal" };
      if (command === "skills_list") return {
        profile: "Personal", repository: "/library", revision: 1, diagnostics: [],
        skills: [{ name: "guide", state: "Not installed", source: true, install: true }],
        target_path: "/project/skills",
      };
    },
  } });
  const view = createSkillsPanel({ id: 1, path: "/project" });
  await view.refresh();
  const row = view.panel.querySelectorAll("li")[0];
  const direct = row.children.filter((entry) => entry.tag === "button");
  assert.deepEqual(direct, []);
  const menus = row.children.filter((entry) => entry.className.includes("action-control"));
  assert.equal(menus.length, 1);
  assert.equal(menus[0].children[0].textContent, "Install…");
  const [trigger, menu] = menus[0].children;
  assert.equal(menu.opened, false);
  trigger.dispatchEvent(new Event("click"));
  assert.equal(trigger.attributes["aria-expanded"], "true");
  assert.deepEqual(menu.querySelectorAll("button").map(({ textContent }) => textContent),
    ["Install copy", "Install symbolic link"]);
  await view.refresh();
  assert.equal(trigger.attributes["aria-expanded"], "false");
});

test("backup names a copy, rejects bad names, and confirms only the current selection", async () => {
  globalThis.document = {
    createElement(tag) { return Object.assign(new Element(), { tag }); },
    getElementById() { return new Element(); },
  };
  globalThis.Option = class { constructor(_label, value) { this.value = value; } };
  const calls = [];
  globalThis.window = { __TAURI_INTERNALS__: {
    async invoke(command, args) {
      calls.push({ command, args });
      if (command === "skills_repository") return { path: { Ok: "/library" }, profile: "personal" };
      if (command === "skills_list") return {
        profile: "Personal", repository: "/library", revision: 1, diagnostics: [],
        skills: [{ name: "guide", state: "Copy changed", mode: "copy", backup: true }],
        target_path: `/project/${args.client}/skills`,
      };
      if (command === "skills_preview_backup") {
        if (args.backupName.includes("/")) throw "Invalid skill name";
        return {
          token: calls.length,
          installation_path: args.request.targetPath + "/guide",
          backup_path: "/library/backups/guide/" + args.backupName,
        };
      }
    },
  } };
  const view = createSkillsPanel({ id: 42, path: "/project" });
  const tick = () => new Promise(setImmediate);
  const button = (label) => view.panel.querySelectorAll("button").find((node) => node.textContent === label);
  const press = (label) => {
    assert.ok(button(label), label);
    button(label).dispatchEvent(new Event("click"));
  };
  const input = () => view.panel.querySelectorAll("input").at(-1);
  const copyCommands = (command) => calls.filter((call) => call.command === command);
  await view.refresh();
  press("Back up copy…");
  input().value = "bad/name";
  press("Preview backup");
  await tick();
  assert.equal(input().disabled, false);
  assert.equal(copyCommands("skills_commit").length, 0);
  input().value = "review";
  press("Preview backup");
  await tick();
  const preview = view.panel.querySelectorAll("p").map((node) => node.textContent).join("\n");
  for (const text of ["Personal", "Workspace", "Codex", "/project/codex/skills/guide", "/library/backups/guide/review"]) {
    assert.ok(preview.includes(text), text);
  }
  const oldConfirm = button("Confirm backup");
  const selectedClient = view.panel.querySelectorAll("select")[1];
  selectedClient.value = "claude";
  selectedClient.dispatchEvent(new Event("change"));
  await tick();
  oldConfirm.dispatchEvent(new Event("click"));
  assert.equal(copyCommands("skills_commit").length, 0);
  press("Back up copy…");
  input().value = "review";
  press("Preview backup");
  await tick();
  assert.equal(copyCommands("skills_preview_backup").at(-1).args.request.client, "claude");
  press("Confirm backup");
  await tick();
  assert.equal(copyCommands("skills_commit").length, 1);
});

test("reviews a move before confirmation and displays any retained recovery path", async () => {
  globalThis.document = { createElement: (tag) => Object.assign(new Element(), { tag }) };
  globalThis.Option = class { constructor(_label, value) { this.value = value; } };
  const calls = [];
  let moved = false;
  let finishPreview;
  globalThis.window = { __TAURI_INTERNALS__: {
    async invoke(command, args) {
      calls.push({ command, args });
      if (command === "skills_repository") return { path: { Ok: "/library" }, profile: "personal" };
      if (command === "skills_list") return {
        profile: "Personal", repository: "/library", revision: 1, diagnostics: [],
        target_path: "/project/skills",
        skills: moved ? [{ name: "new-guide", source: true }] : [{ name: "guide", backup: true }],
      };
      if (command === "skills_preview_installation_move") {
        const preview = { token: calls.length, installation_path: "/project/skills/guide", source_path: "/library/skills/" + args.sourceName };
        if (args.sourceName === "late") return new Promise((resolve) => { finishPreview = () => resolve(preview); });
        return preview;
      }
      if (command === "skills_commit") {
        if (calls.filter(({ command }) => command === "skills_commit").length === 1) {
          throw "Installation write failed; recover displaced files in /project/skills/.burim-stage-123";
        }
        moved = true;
      }
    },
  } };
  const view = createSkillsPanel({ id: 42, path: "/project" });
  const tick = () => new Promise(setImmediate);
  const button = (label) => view.panel.querySelectorAll("button").find((node) => node.textContent === label);
  const text = () => view.panel.querySelectorAll("p").map((node) => node.textContent).join("\n");
  const click = (node) => { assert.ok(node); node.dispatchEvent(new Event("click")); };
  async function preview(name) {
    click(button("Move installation to source…"));
    view.panel.querySelectorAll("input")[0].value = name;
    click(button("Preview move"));
    await tick();
  }

  await view.refresh();
  assert.ok(button("Copy installation to source…"));
  await preview("late");
  view.leave();
  finishPreview();
  await tick();
  assert.equal(button("Move and remove installation"), undefined);
  assert.ok(calls.some(({ command }) => command === "skills_cancel"));

  await view.refresh();
  await preview("new-guide");
  assert.match(text(), /Personal · Codex/);
  assert.match(text(), /Remove installation {2}\/project\/skills\/guide/);
  assert.match(text(), /Create source {2}\/library\/skills\/new-guide/);
  const cancelled = button("Move and remove installation");
  click(button("Cancel"));
  click(cancelled);
  await tick();
  assert.equal(calls.filter(({ command }) => command === "skills_commit").length, 0);

  await preview("new-guide");
  const first = button("Move and remove installation");
  click(first);
  click(first);
  await tick();
  assert.equal(calls.filter(({ command }) => command === "skills_commit").length, 1);
  assert.match(text(), /Installation write failed.*\/project\/skills\/\.burim-stage-123/);
  assert.doesNotMatch(text(), /Moved guide/);

  await preview("new-guide");
  click(button("Move and remove installation"));
  await tick();
  assert.match(text(), /Moved guide to \/library\/skills\/new-guide/);
  assert.equal(button("Move installation to source…"), undefined);
});

test("copies the selected installation without a backup and discards a stale selection", async () => {
  globalThis.document = { createElement: (tag) => Object.assign(new Element(), { tag }) };
  globalThis.Option = class { constructor(_label, value) { this.value = value; } };
  const commands = [];
  let copyPending;
  let loads = 0;
  globalThis.window = { __TAURI_INTERNALS__: {
    async invoke(command, args) {
      commands.push({ command, args });
      if (command === "skills_repository") return { path: { Ok: "/library" }, profile: "personal" };
      if (command === "skills_list") {
        loads++;
        return { profile: "Personal", repository: "/library", revision: 2, diagnostics: [],
          target_path: "/project/skills", skills: [{ name: "guide", backup: true }] };
      }
      if (command === "skills_prepare_installation_copy") return new Promise((resolve) => { copyPending = resolve; });
      if (command === "skills_copy_installation_to_source") {
        if (args.sourceName === "guide") throw "Source already exists: guide";
        return "/library/skills/" + args.sourceName;
      }
    },
  } };
  const view = createSkillsPanel({ id: 42, path: "/project" });
  const tick = () => new Promise(setImmediate);
  const button = (label) => view.panel.querySelectorAll("button").find((node) => node.textContent === label);
  const input = () => view.panel.querySelectorAll("input")[0];
  const click = (node) => { assert.ok(node); node.dispatchEvent(new Event("click")); };
  const calls = (command) => commands.filter((entry) => entry.command === command).map((entry) => entry.args);
  const select = (token) => copyPending({ token, installation_path: "/project/skills/guide" });

  await view.refresh();
  click(button("Copy installation to source…"));
  view.leave();
  select(1);
  await tick();
  assert.deepEqual(calls("skills_cancel"), [{ id: 42, token: 1 }]);
  assert.equal(button("Copy as source"), undefined);

  await view.refresh();
  click(button("Copy installation to source…"));
  select(2);
  await tick();
  const cancelled = button("Copy as source");
  click(button("Cancel"));
  click(cancelled);
  await tick();
  assert.deepEqual(calls("skills_copy_installation_to_source"), []);

  click(button("Copy installation to source…"));
  select(3);
  await tick();
  input().value = "guide";
  click(button("Copy as source"));
  await tick();
  assert.ok(view.panel.querySelectorAll("p").some((node) => node.textContent.includes("Source already exists: guide")));
  input().value = "independent";
  const submit = button("Copy as source");
  click(submit);
  click(submit);
  await tick();
  assert.deepEqual(calls("skills_copy_installation_to_source").map(({ token, sourceName }) => [token, sourceName]),
    [[3, "guide"], [3, "independent"]]);
  assert.equal(calls("skills_list_backups").length, 0);
  assert.equal(loads, 4);
  assert.ok(view.panel.querySelectorAll("p").some((node) => node.textContent.includes("/library/skills/independent")));
});

test("backup comparison shows empty, matching, changed and failed results and drops a late response", async () => {
  globalThis.document = {
    createElement(tag) { return Object.assign(new Element(), { tag }); },
  };
  globalThis.Option = class { constructor(_label, value) { this.value = value; } };
  let names = [];
  let finishLate;
  globalThis.window = { __TAURI_INTERNALS__: {
    async invoke(command, args) {
      if (command === "skills_repository") return { path: { Ok: "/library" }, profile: "personal" };
      if (command === "skills_list") return {
        profile: "Personal", repository: "/library", revision: 1, diagnostics: [],
        skills: [{ name: "guide", state: "Copy changed", mode: "copy", backup: true }],
        target_path: "/project/.agents/skills",
      };
      if (command === "skills_list_backups") {
        assert.equal(args.request.id, 42);
        assert.equal(args.request.name, "guide");
        return { installation_path: "/project/.agents/skills/guide", names };
      }
      if (command === "skills_compare_backup") {
        if (args.backupName === "missing") throw "Could not open backup missing";
        if (args.backupName === "changed") return { differences: ["Modified · references/guide.md"], stamp: "changed" };
        if (args.backupName === "late") return new Promise((resolve) => { finishLate = resolve; });
        return { differences: [], stamp: "same" };
      }
    },
  } };
  const view = createSkillsPanel({ id: 42, path: "/project" });
  const tick = () => new Promise(setImmediate);
  async function press(label) {
    const button = view.panel.querySelectorAll("button").find((node) => node.textContent === label);
    assert.ok(button, label);
    button.dispatchEvent(new Event("click"));
    await tick();
  }
  const text = () => view.panel.querySelectorAll("p").map((node) => node.textContent).join("\n");
  await view.refresh();
  await press("Compare backups…");
  assert.match(text(), /No backups for this installation/);
  assert.doesNotMatch(text(), /Identical contents/);
  await press("Close comparison");
  names = ["same", "changed", "missing", "late"];
  await press("Compare backups…");
  assert.match(text(), /\/project\/\.agents\/skills\/guide/);
  await press("same");
  assert.match(text(), /Identical contents/);
  await press("changed");
  assert.match(text(), /Modified · references\/guide.md/);
  await press("missing");
  assert.match(text(), /Could not open backup missing/);
  assert.doesNotMatch(text(), /Identical contents|Modified/);
  await press("late");
  view.leave();
  finishLate({ differences: ["Modified · stale.md"], stamp: "late" });
  await tick();
  assert.doesNotMatch(text(), /stale\.md|Comparing/);
});

test("registers the compared backup once, allows a fresh name after collision and discards stale forms", async () => {
  globalThis.document = { createElement: (tag) => Object.assign(new Element(), { tag }) };
  globalThis.Option = class { constructor(_label, value) { this.value = value; } };
  const calls = [];
  let refreshes = 0;
  globalThis.window = { __TAURI_INTERNALS__: {
    async invoke(command, args) {
      if (command === "skills_repository") return { path: { Ok: "/library" }, profile: "personal" };
      if (command === "skills_list") {
        refreshes++;
        return { profile: "Personal", repository: "/library", revision: 4, target_path: "/project/skills",
          diagnostics: [], skills: [{ name: "guide", backup: true }] };
      }
      if (command === "skills_list_backups") return { installation_path: "/project/skills/guide", names: ["first", "second"] };
      if (command === "skills_compare_backup") return { stamp: args.backupName + "-stamp", differences: [] };
      if (command === "skills_promote_backup") {
        calls.push(args);
        if (args.sourceName === "guide") throw "Source already exists: guide";
        return "/library/skills/" + args.sourceName;
      }
    },
  } };
  const view = createSkillsPanel({ id: 2, path: "/project" });
  const tick = () => new Promise(setImmediate);
  const get = (label) => view.panel.querySelectorAll("button").find((node) => node.textContent === label);
  const click = (node) => { assert.ok(node); node.dispatchEvent(new Event("click")); };
  const press = async (label) => { click(get(label)); await tick(); };
  const input = () => view.panel.querySelectorAll("input")[0];
  await view.refresh();
  await press("Compare backups…");
  await press("first");
  await press("Register as source…");
  input().value = "cancelled";
  const cancelled = get("Register source");
  await press("Cancel registration");
  click(cancelled);
  await press("Register as source…");
  const old = get("Register source");
  input().value = "old";
  await press("second");
  click(old);
  assert.equal(calls.length, 0);
  await press("Register as source…");
  input().value = "guide";
  await press("Register source");
  assert.ok(view.panel.querySelectorAll("p").some((p) => p.textContent.includes("already exists: guide")));
  input().value = "independent";
  const confirm = get("Register source");
  click(confirm);
  click(confirm);
  await tick();
  assert.deepEqual(calls.map((args) => [args.sourceName, args.backupName, args.stamp]),
    [["guide", "second", "second-stamp"], ["independent", "second", "second-stamp"]]);
  assert.equal(refreshes, 2);
  assert.ok(view.panel.querySelectorAll("p").some((p) => p.textContent.includes("/library/skills/independent")));
});

test("restore requires the selected confirmation and compares again after one commit", async () => {
  globalThis.document = { createElement: (tag) => Object.assign(new Element(), { tag }) };
  globalThis.Option = class { constructor(_label, value) { this.value = value; } };
  const calls = [];
  let token = 0;
  let finishPreview;
  let committed = false;
  globalThis.window = { __TAURI_INTERNALS__: {
    async invoke(command, args) {
      calls.push({ command, args });
      if (command === "skills_repository") return { path: { Ok: "/library" }, profile: "personal" };
      if (command === "skills_list") return {
        profile: "Personal", repository: "/library", revision: 1, diagnostics: [],
        skills: [{ name: "guide", state: "Copy changed", mode: "copy", backup: true }],
        target_path: "/project/.agents/skills",
      };
      const installation_path = "/project/.agents/skills/guide";
      if (command === "skills_list_backups") return { installation_path, names: ["first", "second"] };
      if (command === "skills_compare_backup") return { differences: committed ? [] : ["Modified · SKILL.md"], stamp: "first-stamp" };
      if (command === "skills_preview_restore") {
        const preview = { token: ++token, installation_path, effects: ["Overwrite · SKILL.md"], warning: "High · SKILL.md" };
        if (args.backupName === "second") return new Promise((resolve) => { finishPreview = () => resolve(preview); });
        return preview;
      }
      if (command === "skills_commit") committed = true;
    },
  } };
  const view = createSkillsPanel({ id: 42, path: "/project" });
  const tick = () => new Promise(setImmediate);
  const button = (label) => view.panel.querySelectorAll("button").find((node) => node.textContent === label);
  async function press(label) {
    assert.ok(button(label), label);
    button(label).dispatchEvent(new Event("click"));
    await tick();
  }
  const text = () => view.panel.querySelectorAll("p").map((node) => node.textContent).join("\n");
  await view.refresh();
  await press("Compare backups…");
  await press("first");
  await press("Restore backup…");
  assert.match(text(), /Overwrite · SKILL\.md/);
  assert.match(text(), /High · SKILL\.md/);
  const cancelled = button("Confirm restore");
  await press("Cancel restore");
  cancelled.dispatchEvent(new Event("click"));
  assert.ok(calls.some(({ command, args }) => command === "skills_cancel" && args.token === 1));
  await press("Restore backup…");
  const superseded = button("Confirm restore");
  await press("second");
  superseded.dispatchEvent(new Event("click"));
  await press("Restore backup…");
  view.leave();
  finishPreview();
  await tick();
  assert.ok(!button("Confirm restore"));
  assert.ok(calls.some(({ command, args }) => command === "skills_cancel" && args.token === 3));
  assert.ok(!calls.some(({ command }) => command === "skills_commit"));

  await view.refresh();
  await press("Compare backups…");
  await press("first");
  await press("Restore backup…");
  const confirm = button("Confirm restore");
  confirm.dispatchEvent(new Event("click"));
  confirm.dispatchEvent(new Event("click"));
  await tick();
  assert.deepEqual(calls.filter(({ command }) => command === "skills_commit").map(({ args }) => args.token), [4]);
  assert.equal(calls.at(-1).command, "skills_compare_backup");
  assert.match(text(), /Restored first/);
  assert.match(text(), /Identical contents/);
});

test("reconnect previews all paths and requires confirmation for the current client", async () => {
  globalThis.document = {
    createElement(tag) { return Object.assign(new Element(), { tag }); },
    getElementById() { return new Element(); },
  };
  globalThis.Option = class { constructor(_label, value) { this.value = value; } };
  const calls = [];
  let installed = false;
  globalThis.window = { __TAURI_INTERNALS__: {
    async invoke(command, args) {
      calls.push({ command, args });
      if (command === "skills_repository") return { path: { Ok: "/library" }, profile: "personal" };
      if (command === "skills_list") {
        return { profile: "Personal", skills: [
          { name: "guide", source: true, state: installed ? "Linked" : "Broken link", reconnect: !installed },
          { name: "renamed", state: "Name sync pending", name_sync: "new-name" },
        ], diagnostics: [], target_path: `/project/${args.client}/skills` };
      }
      if (command === "skills_prepare") {
        return {
          token: calls.length, target_path: args.request.targetPath + "/guide",
          reconnect: { old_destination: "../missing", source_path: "/library/skills/guide" },
          confirmation: "High risk. Review this source.",
        };
      }
      if (command === "skills_commit") installed = true;
    },
  } };
  const view = createSkillsPanel({ id: 42, path: "/project" });
  const tick = () => new Promise(setImmediate);
  const button = (label) => view.panel.querySelectorAll("button").find((node) => node.textContent === label);
  const press = (label) => {
    assert.ok(button(label), label);
    button(label).dispatchEvent(new Event("click"));
  };
  const changed = () => calls.filter(({ command }) => command === "skills_commit").length;
  await view.refresh();
  press("Reconnect link");
  await tick();
  const preview = view.panel.querySelectorAll("p").map((node) => node.textContent).join("\n");
  for (const text of ["Personal", "Codex", "/project/codex/skills/guide", "../missing", "/library/skills/guide", "High risk"]) {
    assert.ok(preview.includes(text), text);
  }
  press("Cancel");
  await tick();
  assert.equal(changed(), 0);
  press("Reconnect link");
  await tick();
  const previous = button("Confirm reconnection");
  const client = view.panel.querySelectorAll("select")[1];
  client.value = "claude";
  client.dispatchEvent(new Event("change"));
  await tick();
  previous.dispatchEvent(new Event("click"));
  assert.equal(changed(), 0);
  press("Reconnect link");
  await tick();
  assert.equal(calls.at(-1).args.request.client, "claude");
  press("Confirm reconnection");
  await tick();
  assert.equal(changed(), 1);
  assert.ok(!button("Reconnect link"));
  assert.ok(button("Apply new name"));
});

test("cleanup previews the selected broken link and abandons outdated confirmation", async () => {
  globalThis.document = {
    createElement(tag) { return Object.assign(new Element(), { tag }); },
    getElementById() { return new Element(); },
  };
  globalThis.Option = class { constructor(_label, value) { this.value = value; } };
  const commits = [];
  globalThis.window = { __TAURI_INTERNALS__: {
    async invoke(command, args) {
      if (command === "skills_repository") return { path: { Ok: "/library" }, profile: "personal" };
      if (command === "skills_list") return {
        profile: "Personal", diagnostics: [], target_path: `/home/${args.client}/skills`,
        skills: commits.length ? [] : [{ name: "guide", state: "Broken link", cleanup: true }],
      };
      if (command === "skills_prepare") {
        assert.equal(args.request.action, "cleanupLink");
        return {
          token: args.request.client === "codex" ? 1 : 2,
          target_path: args.request.targetPath + "/guide",
          cleanup: { old_destination: "../missing", updates_record: args.request.client === "codex" },
        };
      }
      if (command === "skills_commit") commits.push(args.token);
    },
  } };
  const view = createSkillsPanel({});
  const tick = () => new Promise(setImmediate);
  const button = (label) => view.panel.querySelectorAll("button").find((node) => node.textContent === label);
  const press = (label) => {
    assert.ok(button(label), label);
    button(label).dispatchEvent(new Event("click"));
  };
  const preview = () => view.panel.querySelectorAll("p").map((node) => node.textContent).join("\n");
  await view.refresh();
  press("Clean up broken link");
  await tick();
  for (const text of ["Personal", "Global", "Codex", "/home/codex/skills/guide", "../missing", "Remove this global installation record"]) {
    assert.ok(preview().includes(text), text);
  }
  press("Cancel");
  await tick();
  assert.deepEqual(commits, []);
  press("Clean up broken link");
  await tick();
  const previous = button("Confirm cleanup");
  document.documentElement = {};
  document.querySelectorAll = view.panel.querySelectorAll.bind(view.panel);
  document.dispatchEvent = () => {};
  try {
    setLocale("ko");
    assert.equal(document.documentElement.lang, "ko");
    assert.equal(button("정리 확인"), previous);
    assert.match(preview(), /기존 대상  \.\.\/missing/);
    assert.match(preview(), /링크와 해당 전역 설치 기록을 제거합니다/);
    assert.deepEqual(commits, []);
  } finally {
    setLocale("en");
  }
  const client = view.panel.querySelectorAll("select")[1];
  client.value = "claude";
  client.dispatchEvent(new Event("change"));
  await tick();
  previous.dispatchEvent(new Event("click"));
  assert.deepEqual(commits, []);
  press("Clean up broken link");
  await tick();
  assert.match(preview(), /Claude Code/);
  assert.match(preview(), /Remove only the link/);
  press("Confirm cleanup");
  await tick();
  assert.deepEqual(commits, [2]);
  assert.ok(!button("Clean up broken link"));
});

test("link details follow the selected installation without preparing a change", async () => {
  globalThis.document = {
    createElement(tag) { return Object.assign(new Element(), { tag }); },
    getElementById() { return new Element(); },
  };
  globalThis.Option = class { constructor(_label, value) { this.value = value; } };
  const calls = [];
  let restored = false;
  globalThis.window = { __TAURI_INTERNALS__: {
    async invoke(command, args) {
      calls.push(command);
      if (command === "skills_repository") {
        return { path: { Ok: "/library" }, profile: "personal" };
      }
      if (command === "skills_list") {
        const key = `${args.id ?? "global"}-${args.client}`;
        return {
          target_path: `/${key}/skills`, diagnostics: [],
          skills: [{
            name: "guide", state: restored ? "Linked" : "Broken link", mode: "symlink",
            link: {
              installation_path: `/${key}/skills/guide`,
              destination: `../${key}-source`,
              target: restored ? "exists" : "missing",
            },
          }],
        };
      }
    },
  } };

  const globalView = createSkillsPanel({});
  const projectView = createSkillsPanel({ id: 42, path: "/project" });
  const values = ({ panel }) => panel.querySelectorAll("dd").map((node) => node.textContent);
  for (const [view, scope] of [[globalView, "global"], [projectView, 42]]) {
    await view.refresh();
    assert.deepEqual(values(view), [`/${scope}-codex/skills/guide`, `../${scope}-codex-source`, "Missing"]);
    const client = view.panel.querySelectorAll("select")[1];
    client.value = "claude";
    client.dispatchEvent(new Event("change"));
    await new Promise(setImmediate);
    assert.deepEqual(values(view), [`/${scope}-claude/skills/guide`, `../${scope}-claude-source`, "Missing"]);
  }
  restored = true;
  const refresh = projectView.panel.querySelectorAll("button").find((node) => node.attributes["aria-label"] === "Refresh");
  refresh.dispatchEvent(new Event("click"));
  await new Promise(setImmediate);
  assert.deepEqual(values(projectView), ["/42-claude/skills/guide", "../42-claude-source", "Exists"]);
  assert.ok(calls.every((command) => ["skills_leave", "skills_repository", "skills_list"].includes(command)));
});

test("Skills previews both installation modes and rejects a preview from a closed view", async () => {
  globalThis.document = {
    createElement(tag) { return Object.assign(new Element(), { tag }); },
  };
  globalThis.Option = class { constructor(_label, value) { this.value = value; } };
  const calls = [];
  let installed = false;
  let resolvePreview;
  const target = "/project/.agents/skills";
  globalThis.window = { __TAURI_INTERNALS__: {
    async invoke(command, args) {
      calls.push({ command, args });
      switch (command) {
        case "skills_repository": return { path: { Ok: "/library" }, profile: "personal" };
        case "skills_list": return {
          skills: [{ name: "demo", state: installed ? "Linked" : "Not installed",
            source: true, install: !installed, remove: installed, mode: installed ? "symlink" : null }],
          diagnostics: [], revision: 1, repository: "/library", target_path: target,
        };
        case "skills_prepare":
          return new Promise((resolve) => {
            resolvePreview = () => resolve({
              token: calls.length, target_path: target + "/demo",
              confirmation: args.request.action === "remove" ? "Linked" : null,
            });
          });
        case "skills_commit": installed = !installed; break;
      }
    },
  } };
  const { panel, refresh, leave } = createSkillsPanel(
    { id: 42, path: "/project" }, undefined, async () => refresh(),
  );
  const tick = () => new Promise(setImmediate);
  const button = (label) => {
    const found = panel.querySelectorAll("button").find((item) => item.textContent === label);
    assert.ok(found, label);
    return found;
  };
  const press = (label) => button(label).dispatchEvent(new Event("click"));
  const requests = () => calls.filter(({ command }) => command === "skills_prepare").map(({ args }) => args.request);
  const commits = () => calls.filter(({ command }) => command === "skills_commit").length;
  await refresh();

  press("Install copy");
  assert.equal(requests()[0].action, "install");
  resolvePreview();
  await tick();
  press("Cancel");
  await tick();
  assert.equal(commits(), 0);

  press("Install symbolic link");
  assert.deepEqual(requests()[1], { ...requests()[0], generation: requests()[1].generation, action: "installLink" });
  resolvePreview();
  await tick();
  assert.ok(panel.querySelectorAll("p").some((item) => item.textContent.includes(target + "/demo")));
  press("Confirm installation");
  await tick();
  assert.equal(commits(), 1);
  assert.ok(panel.querySelectorAll("span").some((item) => item.textContent.includes("Symbolic link")));

  press("Remove symbolic link");
  assert.equal(requests()[2].action, "remove");
  leave();
  resolvePreview();
  await tick();
  assert.ok(calls.some(({ command }) => command === "skills_cancel"));
  assert.equal(commits(), 1);
  await refresh();
  press("Remove symbolic link");
  resolvePreview();
  await tick();
  press("Confirm removal");
  await tick();
  assert.equal(commits(), 2);
  button("Install copy");
});

test("Skills sync shows the selected paths and discards confirmation after context changes", async () => {
  globalThis.document = {
    createElement(tag) { return Object.assign(new Element(), { tag }); },
  };
  globalThis.Option = class { constructor(_label, value) { this.value = value; } };
  const calls = [];
  const target = "/project/.claude/skills";
  let profile = "personal";
  let finishPreview;
  let state = "Both changed";
  const effects = ["Overwrite · SKILL.md", "Delete · notes.md", "Add · references/new.md"];
  globalThis.window = { __TAURI_INTERNALS__: {
    async invoke(command, args) {
      calls.push({ command, args });
      const repository = "/" + profile;
      switch (command) {
        case "skills_repository": return { path: { Ok: repository }, profile };
        case "skills_list": return {
          skills: [{ name: "demo", state, source: true, mode: "copy", remove: true,
            sync: state !== "In sync" }],
          diagnostics: [], revision: 1, repository, target_path: target,
        };
        case "skills_prepare":
          return new Promise((resolve) => {
            finishPreview = () => resolve({
              token: calls.length, target_path: target + "/demo",
              sync: { source_path: repository + "/skills/demo", state, effects },
            });
          });
        case "skills_commit": state = "In sync"; break;
      }
    },
  } };
  const { panel, refresh, leave } = createSkillsPanel(
    { id: 42, path: "/project" }, undefined, async (next) => {
      profile = next;
      await refresh();
    });
  const tick = () => new Promise(setImmediate);
  const getButton = (label) => panel.querySelectorAll("button").find((item) => item.textContent === label);
  const press = (label) => {
    const button = getButton(label);
    assert.ok(button, label);
    button.dispatchEvent(new Event("click"));
  };
  const commits = () => calls.filter(({ command }) => command === "skills_commit").length;
  await refresh();
  const [profileSelect, clientSelect] = panel.querySelectorAll("select");
  clientSelect.value = "claude";
  clientSelect.dispatchEvent(new Event("change"));
  await tick();

  press("Sync copy");
  assert.deepEqual(calls.at(-1).args.request, {
    id: 42, client: "claude", name: "demo", action: "syncCopy", revision: 1,
    repository: "/personal", targetPath: target, generation: 2,
  });
  finishPreview();
  await tick();
  const text = panel.querySelectorAll("p").map((item) => item.textContent).join(" ");
  assert.match(text, /Claude Code.*Both changed.*from \/personal\/skills\/demo to \/project\/\.claude\/skills\/demo/i);
  assert.match(text, /local changes.*replaced/i);
  const visibleEffects = () => panel.querySelectorAll("li").map((item) => item.textContent)
    .filter((text) => /^(Add|Overwrite|Delete) · /.test(text));
  assert.deepEqual(visibleEffects(), effects);
  press("Cancel");
  await tick();
  assert.equal(commits(), 0);
  assert.deepEqual(visibleEffects(), []);

  for (const changeContext of [
    () => { clientSelect.value = "codex"; clientSelect.dispatchEvent(new Event("change")); },
    () => { profileSelect.value = "work"; profileSelect.dispatchEvent(new Event("change")); },
    leave,
  ]) {
    press("Sync copy");
    changeContext();
    const before = calls.length;
    finishPreview();
    await tick();
    assert.equal(getButton("Confirm sync"), undefined);
    assert.equal(commits(), 0);
    assert.ok(calls.slice(before).some(({ command }) => command === "skills_cancel"));
  }
  await refresh();
  press("Sync copy");
  finishPreview();
  await tick();
  press("Confirm sync");
  await tick();
  assert.equal(commits(), 1);
  assert.equal(getButton("Sync copy"), undefined);
  assert.ok(panel.querySelectorAll("span").some((item) => item.textContent.includes("In sync")));
});

test("Skills confirms each conversion direction and recovers from an outdated confirmation", async () => {
  globalThis.document = {
    createElement(tag) { return Object.assign(new Element(), { tag }); },
  };
  globalThis.Option = class { constructor(_label, value) { this.value = value; } };
  let mode = "copy";
  let state = "Copy changed";
  let commits = 0;
  let commandAction;
  let failCommit = true;
  const target = "/project/.claude/skills";
  const repository = "/library";
  globalThis.window = { __TAURI_INTERNALS__: {
    async invoke(command, args) {
      switch (command) {
        case "skills_repository": return { path: { Ok: repository }, profile: "personal" };
        case "skills_list": return {
          skills: [{
            name: "demo", state, source: true, mode,
            conversion: mode === "copy" ? "convertToLink" : "convertToCopy",
          }],
          diagnostics: [], revision: 1, repository, target_path: target,
        };
        case "skills_prepare":
          commandAction = args.request.action;
          assert.equal(args.request.client, "claude");
          return {
            token: 5, target_path: target + "/demo",
            conversion: { source_path: repository + "/skills/demo", state },
          };
        case "skills_commit":
          commits++;
          if (failCommit) {
            failCommit = false;
            throw "Changed since selection";
          }
          mode = commandAction === "convertToLink" ? "symlink" : "copy";
          state = mode === "copy" ? "In sync" : "Linked";
          return;
      }
    },
  } };
  const { panel, refresh, leave } = createSkillsPanel({ id: 42, path: "/project" });
  const tick = () => new Promise(setImmediate);
  const button = (label) => panel.querySelectorAll("button").find((item) => item.textContent === label);
  const press = (label) => {
    const item = button(label);
    assert.ok(item, label);
    item.dispatchEvent(new Event("click"));
  };
  const text = () => panel.querySelectorAll("p").map((item) => item.textContent).join(" ");
  const [profileSelect, clientSelect] = panel.querySelectorAll("select");
  clientSelect.value = "claude";
  await refresh();

  press("Convert to symbolic link");
  await tick();
  assert.match(text(), /Claude Code.*Copy → Symbolic link.*\/library\/skills\/demo.*\/project\/\.claude\/skills\/demo/i);
  assert.match(text(), /Local changes will be replaced/i);
  press("Cancel");
  await tick();
  assert.equal(commits, 0);

  for (const switchContext of [
    () => clientSelect.dispatchEvent(new Event("change")),
    () => profileSelect.dispatchEvent(new Event("change")),
    leave,
  ]) {
    press("Convert to symbolic link");
    await tick();
    const expired = button("Confirm conversion");
    switchContext();
    expired.dispatchEvent(new Event("click"));
    await tick();
    assert.equal(commits, 0);
    await refresh();
  }

  for (let index = 0; index < 2; index++) {
    press("Convert to symbolic link");
    await tick();
    press("Confirm conversion");
    await tick();
    if (index === 0) assert.match(text(), /Changed since selection/);
  }
  assert.equal(mode, "symlink");
  press("Convert to copy");
  await tick();
  assert.match(text(), /Symbolic link → Copy.*current files/i);
  press("Confirm conversion");
  await tick();
  assert.equal(mode, "copy");
  assert.ok(panel.querySelectorAll("span").some((item) => item.textContent.includes("In sync")));
});

test("Global Skills previews a rename, preserves cancellation, and refreshes after confirmation", async () => {
  globalThis.document = {
    createElement(tag) { return Object.assign(new Element(), { tag }); },
    getElementById() { return new Element(); },
  };
  globalThis.Option = class { constructor(_label, value) { this.value = value; } };
  let name = "guide";
  let committed = 0;
  globalThis.window = { __TAURI_INTERNALS__: {
    async invoke(command, args) {
      switch (command) {
        case "skills_repository": return { path: { Ok: "/library" }, profile: "personal" };
        case "skills_list": return {
          skills: [{ name, state: "Linked", source: true }],
          diagnostics: [], revision: 1, repository: "/library", target_path: "/home/.agents/skills",
        };
        case "skills_preview_rename":
          assert.equal(args.name, "guide");
          assert.equal(args.newName, "atlas");
          return {
            token: 12, old_path: "/library/skills/guide", new_path: "/library/skills/atlas",
            impact: [{ client: "codex", mode: "copy", old_path: "/a/guide",
              new_path: "/a/atlas", deferred_reason: "Copy changed" }],
          };
        case "skills_commit":
          assert.equal(args.token, 12);
          committed++;
          name = "atlas";
          return;
      }
    },
  } };
  const { panel, refresh, leave } = createSkillsPanel({ id: null });
  const tick = () => new Promise(setImmediate);
  const button = (label) => panel.querySelectorAll("button").find((item) => item.textContent === label);
  const press = (label) => {
    const item = button(label);
    assert.ok(item, label);
    item.dispatchEvent(new Event("click"));
  };
  const preview = async () => {
    press("Rename source…");
    panel.querySelectorAll("input")[0].value = "atlas";
    press("Preview rename");
    await tick();
  };
  await refresh();
  await preview();
  const impact = panel.querySelectorAll("p").map(({ textContent }) => textContent).join(" ");
  assert.match(impact, /\/library\/skills\/guide.*\/library\/skills\/atlas/s);
  assert.match(impact, /Copy changed.*Codex.*\/a\/guide.*\/a\/atlas/s);
  press("Cancel");
  await tick();
  assert.equal(committed, 0);
  await preview();
  const expired = button("Confirm rename");
  leave();
  expired.dispatchEvent(new Event("click"));
  assert.equal(committed, 0);
  await refresh();
  await preview();
  press("Confirm rename");
  await tick();
  assert.equal(committed, 1);
  const row = panel.querySelectorAll("li").find((item) => item.className === "skill-row");
  assert.equal(row.querySelectorAll("strong")[0].textContent, "atlas");
});

test("recovers an absent installation only after confirming the selected backup and view", async () => {
  globalThis.document = { createElement: (tag) => Object.assign(new Element(), { tag }) };
  globalThis.Option = class { constructor(_label, value) { this.value = value; } };
  const calls = [];
  const installation_path = "/project/.agents/skills/guide";
  let token = 0;
  globalThis.window = { __TAURI_INTERNALS__: {
    async invoke(command, args) {
      calls.push({ command, args });
      switch (command) {
        case "skills_repository": return { path: { Ok: "/library" }, profile: "personal" };
        case "skills_list": return {
          profile: "Personal", repository: "/library", revision: 4,
          target_path: "/project/.agents/skills", diagnostics: [], skills: [],
        };
        case "skills_recovery_backups": return ["first", "second"].map(
          (backup_name) => ({ name: "guide", backup_name, installation_path }),
        );
        case "skills_preview_recovery": return {
          token: ++token, installation_path, warning: "High · SKILL.md",
          effects: ["Restore · SKILL.md", "Restore · notes.md"],
        };
      }
    },
  } };
  const view = createSkillsPanel({ id: 42, path: "/project" });
  const button = (label) => view.panel.querySelectorAll("button").find((node) => node.textContent === label);
  async function press(label) {
    assert.ok(button(label), label);
    button(label).dispatchEvent(new Event("click"));
    await new Promise(setImmediate);
  }
  await view.refresh();
  await press("Recover from backup…");
  await press("guide · second");
  const preview = view.panel.querySelectorAll("p").map((node) => node.textContent).join("\n");
  assert.match(preview, /guide · second · Personal · Codex/);
  assert.ok(preview.includes(installation_path));
  assert.match(preview, /High · SKILL.md/);
  assert.match(preview, /Restore · notes.md/);
  const expired = button("Confirm recovery");
  await press("Cancel");
  expired.dispatchEvent(new Event("click"));
  assert.ok(!calls.some(({ command }) => command === "skills_commit"));

  await press("Recover from backup…");
  await press("guide · first");
  const accept = button("Confirm recovery");
  accept.dispatchEvent(new Event("click"));
  accept.dispatchEvent(new Event("click"));
  await new Promise(setImmediate);
  assert.deepEqual(calls.filter(({ command }) => command === "skills_commit").map(({ args }) => args), [
    { id: 42, token: 2 },
  ]);
  const list = calls.find(({ command }) => command === "skills_recovery_backups");
  assert.equal(list.args.request.id, 42);
  assert.equal(list.args.request.client, "codex");
  assert.equal(list.args.request.revision, 4);
  assert.match(view.panel.querySelectorAll("p").map((node) => node.textContent).join("\n"), /Recovered guide from first/);
});

test("deletes only a confirmed backup and refreshes the active backup list", async () => {
  globalThis.document = { createElement: (tag) => Object.assign(new Element(), { tag }) };
  globalThis.Option = class { constructor(_label, value) { this.value = value; } };
  const installation_path = "/project/.agents/skills/guide";
  for (const installed of [true, false]) {
    const calls = [];
    const names = ["first", "second"];
    let token = 0;
    let failCommit = true;
    let finishPreview;
    globalThis.window = { __TAURI_INTERNALS__: {
      async invoke(command, args) {
        calls.push({ command, args });
        switch (command) {
          case "skills_repository": return { path: { Ok: "/library" }, profile: "personal" };
          case "skills_list": return {
            profile: "Personal", repository: "/library", revision: 4,
            target_path: "/project/.agents/skills", diagnostics: [],
            skills: installed ? [{ name: "guide", mode: "copy", backup: true }] : [],
          };
          case "skills_list_backups": return { installation_path, names: [...names] };
          case "skills_compare_backup": return { differences: [], stamp: "comparison" };
          case "skills_recovery_backups": return names.map(
            (backup_name) => ({ name: "guide", backup_name, installation_path }),
          );
          case "skills_preview_backup_deletion": {
            const response = {
              token: ++token, installation_path, backup_path: "/library/backups/guide/first",
            };
            if (token === 1) return new Promise((resolve) => { finishPreview = () => resolve(response); });
            return response;
          }
          case "skills_commit":
            if (failCommit) throw Error("Access denied");
            names.shift();
        }
      },
    } };
    const view = createSkillsPanel({ id: 42, path: "/project" });
    const buttons = () => view.panel.querySelectorAll("button");
    const button = (label) => buttons().find((node) => node.textContent === label);
    const tick = () => new Promise(setImmediate);
    async function press(label) {
      assert.ok(button(label), label);
      button(label).dispatchEvent(new Event("click"));
      await tick();
    }
    const open = () => press(installed ? "Compare backups…" : "Recover from backup…");
    async function deleteFirst() {
      if (installed) await press("first");
      await press("Delete backup…");
    }
    await view.refresh();
    await open();
    await deleteFirst();
    assert.equal(calls.at(-1).args.backupName, "first");
    view.leave();
    finishPreview();
    await tick();
    assert.ok(!button("Confirm deletion"));
    assert.ok(calls.some(({ command, args }) => command === "skills_cancel" && args.token === 1));

    await view.refresh();
    await open();
    await deleteFirst();
    const preview = view.panel.querySelectorAll("p").map((node) => node.textContent).join("\n");
    assert.match(preview, /guide · first · Personal · Codex/);
    assert.ok(preview.includes(installation_path));
    assert.ok(preview.includes("/library/backups/guide/first"));
    const expired = button("Confirm deletion");
    await press("Cancel");
    expired.dispatchEvent(new Event("click"));
    assert.ok(!calls.some(({ command }) => command === "skills_commit"));

    await deleteFirst();
    await press("Confirm deletion");
    assert.match(view.panel.querySelectorAll("p").map((node) => node.textContent).join("\n"), /Access denied/);
    assert.ok(button(installed ? "first" : "guide · first"));
    failCommit = false;

    await deleteFirst();
    const accept = button("Confirm deletion");
    accept.dispatchEvent(new Event("click"));
    accept.dispatchEvent(new Event("click"));
    await tick();
    assert.deepEqual(calls.filter(({ command }) => command === "skills_commit").map(({ args }) => args.token), [3, 4]);
    assert.ok(!button(installed ? "first" : "guide · first"));
    assert.ok(button(installed ? "second" : "guide · second"));
  }
});

test("exports only source rows and ignores the outcome of an older save dialog", async () => {
  globalThis.document = {
    createElement: (tag) => Object.assign(new Element(), { tag }),
    getElementById: () => new Element(),
  };
  globalThis.Option = class { constructor(_label, value) { this.value = value; } };
  let revision = 1;
  globalThis.window = { __TAURI_INTERNALS__: {
    async invoke(command) {
      const repository = revision === 1 ? "/personal" : "/work";
      if (command === "skills_repository") return { path: { Ok: repository }, revision };
      if (command === "skills_list") return {
        repository, revision, diagnostics: [], target_path: "/global",
        skills: [{ name: "guide", source: true }, { name: "install-only" }],
      };
    },
  } };
  const calls = [];
  let complete;
  const view = createSkillsPanel({}, undefined, undefined, {
    exportSkillArchive(...args) {
      calls.push(args);
      return new Promise((resolve) => { complete = resolve; });
    },
  });
  const exports = () => view.panel.querySelectorAll("button")
    .filter((button) => button.textContent === "Export archive…");
  const press = () => exports()[0].dispatchEvent(new Event("click"));
  const notices = () => view.panel.querySelectorAll("p").map((node) => node.textContent).join("\n");
  const tick = () => new Promise(setImmediate);
  await view.refresh();
  assert.equal(exports().length, 1);
  press();
  press();
  assert.deepEqual(calls, [["guide", "/personal", 1]]);
  revision = 2;
  await view.refresh();
  complete("/out/personal.json");
  await tick();
  assert.doesNotMatch(notices(), /personal\.json/);
  press();
  complete();
  await tick();
  assert.doesNotMatch(notices(), /Exported/);
  press();
  complete("/out/work.json");
  await tick();
  assert.deepEqual(calls.at(-1), ["guide", "/work", 2]);
  assert.match(notices(), /Exported guide to \/out\/work\.json/);
});

test("Global Skills deletes only after confirmation and discards outdated previews", async () => {
  globalThis.document = {
    createElement: (tag) => Object.assign(new Element(), { tag }),
    getElementById: () => new Element(),
  };
  globalThis.Option = class { constructor(_label, value) { this.value = value; } };
  const calls = [];
  const cancelled = [];
  let previewDone;
  let deleted = false;
  let revision = 1;
  globalThis.window = { __TAURI_INTERNALS__: {
    async invoke(command, args) {
      const profile = revision === 2 ? "work" : "personal";
      const repository = ["/personal", "/work", "/other-personal"][revision - 1];
      switch (command) {
        case "skills_repository": return { path: { Ok: repository }, profile, revision };
        case "skills_list": return {
          repository, revision, diagnostics: [], target_path: "/global",
          skills: [
            { name: "guide", source: !deleted },
            { name: "install-only", source: false },
          ],
        };
        case "skills_preview_source_deletion":
          assert.deepEqual([args.name, args.repository, args.revision], ["guide", repository, revision]);
          return new Promise((resolve) => { previewDone = resolve; });
        case "skills_cancel":
          cancelled.push(args.token);
          return;
        case "skills_commit":
          calls.push(args.token);
          deleted = true;
          return;
      }
    },
  } };
  const view = createSkillsPanel({}, async () => {
    revision = 3;
    await view.refresh();
  }, async () => {
    revision = 2;
    await view.refresh();
  });
  const buttons = (label) => view.panel.querySelectorAll("button").filter((item) => item.textContent === label);
  const tick = () => new Promise(setImmediate);
  const preview = (token, profile = "Personal", repository = "/personal") => {
    previewDone({ token, profile, source_path: repository + "/skills/guide" });
  };
  const press = (label) => {
    assert.equal(buttons(label).length, 1, label);
    buttons(label)[0].dispatchEvent(new Event("click"));
  };
  await view.refresh();
  press("Delete source…");
  preview(12);
  await tick();
  const impact = view.panel.querySelectorAll("p").map(({ textContent }) => textContent).join("\n");
  for (const text of ["Personal", "/personal/skills/guide", "registered", "copies", "symbolic links"]) {
    assert.ok(impact.includes(text), text);
  }
  const abandoned = buttons("Confirm deletion")[0];
  press("Cancel");
  await tick();
  abandoned.dispatchEvent(new Event("click"));
  assert.deepEqual(calls, []);

  press("Delete source…");
  const profileSelect = view.panel.querySelectorAll("select")[0];
  profileSelect.value = "work";
  profileSelect.dispatchEvent(new Event("change"));
  await tick();
  preview(13);
  await tick();
  assert.equal(buttons("Confirm deletion").length, 0);

  press("Delete source…");
  press("Main Repository…");
  await tick();
  preview(14, "Work", "/work");
  await tick();
  assert.deepEqual(cancelled, [13, 14]);
  assert.equal(buttons("Confirm deletion").length, 0);

  press("Delete source…");
  preview(15, "Personal", "/other-personal");
  await tick();
  const confirm = buttons("Confirm deletion")[0];
  confirm.dispatchEvent(new Event("click"));
  confirm.dispatchEvent(new Event("click"));
  await tick();
  assert.deepEqual(calls, [15]);
  assert.equal(buttons("Delete source…").length, 0);
  assert.match(view.panel.querySelectorAll("p").map(({ textContent }) => textContent).join(" "), /Deleted source guide/);
});

test("installation diagnostics use the selected tab and client and discard previous responses", async () => {
  globalThis.document = { createElement: (tag) => Object.assign(new Element(), { tag }) };
  globalThis.Option = class { constructor(_label, value) { this.value = value; } };
  const requests = [];
  globalThis.window = { __TAURI_INTERNALS__: {
    async invoke(command, args) {
      if (command === "skills_repository") return { path: { Ok: "/library" }, profile: "personal" };
      if (command === "skills_list") return {
        profile: "Personal", repository: "/library", revision: 1, diagnostics: [],
        skills: [{ name: "guide", state: "Copy changed" }, { name: "source-only", state: "Not installed" }],
        target_path: `/project/${args.id}/${args.client}/skills`,
      };
      if (command === "skills_installation_diagnostics") {
        return new Promise((resolve) => requests.push({ request: args.request, resolve }));
      }
    },
  } };
  const dialog = Object.assign(new Element(), {
    open: false,
    parts: new Map(),
    querySelector(id) {
      if (!this.parts.has(id)) this.parts.set(id, Object.assign(new Element(), { ownerDocument: document }));
      return this.parts.get(id);
    },
    showModal() { this.open = true; },
    close() { this.open = false; },
  });
  const { createSkillDiagnostics } = await import("./skill-diagnostics.js");
  const diagnostics = createSkillDiagnostics(dialog, window.__TAURI_INTERNALS__.invoke);
  const a = createSkillsPanel({ id: 42, path: "/project/42" }, null, null, { diagnostics });
  const b = createSkillsPanel({ id: 43, path: "/project/43" }, null, null, { diagnostics });
  const buttons = (view) => view.panel.querySelectorAll("button")
    .filter(({ textContent }) => textContent === "Diagnose installation");
  const press = (button) => button.dispatchEvent(new Event("click"));
  const part = (name) => dialog.querySelector(`#skill-diagnostics-${name}`);
  const tick = () => new Promise(setImmediate);
  const report = (index, fields) => {
    const { request, resolve } = requests[index];
    resolve({ installation_path: `${request.targetPath}/guide`, ...fields });
  };

  await a.refresh();
  assert.equal(buttons(a).length, 1);
  const staleButton = buttons(a)[0];
  press(staleButton);
  assert.equal(requests[0].request.id, 42);
  a.leave();
  await b.refresh();
  press(staleButton);
  assert.equal(requests.length, 1);
  press(buttons(b)[0]);
  const client = b.panel.querySelectorAll("select")[1];
  client.value = "claude";
  client.dispatchEvent(new Event("change"));
  await tick();
  press(buttons(b)[0]);
  assert.equal(requests[2].request.id, 43);
  assert.equal(requests[2].request.client, "claude");
  const finding = { path: "SKILL.md", line: 7, risk: "Low", category: "Reference", message: "Missing reference" };
  report(2, { report: { Ok: { findings: [finding], risk: "Low" } } });
  report(1, { report: { Err: "wrong client" } });
  report(0, { report: { Err: "wrong tab" } });
  await tick();
  assert.match(part("context").textContent, /Workspace.*Claude Code[\s\S]*\/project\/43\/claude\/skills\/guide/);
  assert.equal(part("results").querySelectorAll("button").length, 0);
  assert.equal(part("results").children[0].children[0].textContent, "SKILL.md · line 7");
  press(part("recheck"));
  report(3, { destination: "/missing", report: { Err: "Link destination is missing." } });
  await tick();
  assert.match(part("status").textContent, /Cannot inspect.*missing/);
  assert.match(part("context").textContent, /Link destination.*\/missing/);
  assert.equal(part("results").children.length, 0);
});

test("Global Skills copies only eligible Codex invocations and ignores old responses", async () => {
  globalThis.document = {
    createElement: (tag) => Object.assign(new Element(), { tag }),
    getElementById: () => new Element(),
  };
  globalThis.Option = class { constructor(_label, value) { this.value = value; } };
  const pending = [];
  globalThis.window = { __TAURI_INTERNALS__: {
    async invoke(command, args) {
      if (command === "skills_repository") return { path: { Ok: "/library" }, profile: "personal" };
      if (command === "skills_list") return {
        profile: "Personal", repository: "/library", revision: 1, diagnostics: [],
        target_path: `/global/${args.client}/skills`,
        skills: [
          { name: "guide", state: "In sync", codex_invocation: args.client === "codex" },
          { name: "broken", state: "Broken link", codex_invocation: false },
        ],
      };
      if (command === "skills_copy_codex_invocation") {
        return new Promise((resolve, reject) => pending.push({ request: args.request, resolve, reject }));
      }
    },
  } };
  const view = createSkillsPanel({ id: null });
  const buttons = () => view.panel.querySelectorAll("button")
    .filter(({ textContent }) => textContent === "Copy Codex invocation");
  const text = () => view.panel.querySelectorAll("p").map(({ textContent }) => textContent).join("\n");
  const click = (element) => element.dispatchEvent(new Event("click"));
  const tick = () => new Promise(setImmediate);

  await view.refresh();
  assert.equal(buttons().length, 1);
  click(buttons()[0]);
  assert.deepEqual(pending[0].request, {
    id: null, client: "codex", name: "guide", generation: 1,
    revision: 1, repository: "/library", targetPath: "/global/codex/skills",
  });
  pending[0].resolve();
  await tick();
  assert.match(text(), /Copied Codex invocation for guide/);

  const previous = buttons()[0];
  click(previous);
  const client = view.panel.querySelectorAll("select")[1];
  client.value = "claude";
  client.dispatchEvent(new Event("change"));
  await tick();
  click(previous);
  pending[1].resolve();
  await tick();
  assert.equal(buttons().length, 0);
  assert.equal(pending.length, 2);
  assert.doesNotMatch(text(), /Copied Codex invocation/);

  client.value = "codex";
  client.dispatchEvent(new Event("change"));
  await tick();
  click(buttons()[0]);
  pending[2].reject("Installation disappeared.");
  await tick();
  assert.match(text(), /Installation disappeared/);
});

test("registers a reviewed global folder and scopes later changes to the selected path", async () => {
  globalThis.document = {
    createElement: (tag) => Object.assign(new Element(), { tag }),
    getElementById: () => new Element(),
  };
  globalThis.Option = class { constructor(_label, value) { this.value = value; } };
  const basic = "/home/.agents/skills";
  const extra = "/개인 스킬/Codex A";
  const calls = [];
  let registered = false;
  let finishPreview;
  globalThis.window = { __TAURI_INTERNALS__: {
    async invoke(command, args) {
      calls.push({ command, args });
      if (command === "skills_repository") return { path: { Ok: "/library" }, profile: "personal" };
      if (command === "skills_list") return {
        profile: "Personal", repository: "/library", revision: 1, diagnostics: [],
        target_path: args.targetPath ?? basic, target_paths: registered ? [basic, extra] : [basic],
        skills: [{ name: "guide", source: true, state: "Source changed", sync: true }],
      };
      if (command === "skills_preview_target_registration") {
        const result = { token: 10, path: extra, review: [], installations: [
          { name: "guide", mode: "symlink", path: extra + "/guide" },
        ] };
        if (finishPreview === null) return new Promise((resolve) => { finishPreview = () => resolve(result); });
        return result;
      }
      if (command === "skills_prepare") return {
        token: 11, target_path: args.request.targetPath + "/guide",
        sync: { state: "Source changed", source_path: "/library/skills/guide", effects: [] },
      };
      if (command === "skills_commit" && args.token === 10) registered = true;
    },
  } };
  const view = createSkillsPanel({ id: null }, undefined, undefined, {
    chooseTargetDirectory: async () => extra,
  });
  const button = (label) => view.panel.querySelectorAll("button").find((node) => node.textContent === label);
  const press = (node) => { assert.ok(node); node.dispatchEvent(new Event("click")); };
  const tick = () => new Promise(setImmediate);

  await view.refresh();
  finishPreview = null;
  press(button("Add installation folder…"));
  await tick();
  await view.refresh();
  finishPreview();
  await tick();
  assert.equal(button("Confirm registration"), undefined);
  assert.ok(calls.some(({ command, args }) => command === "skills_cancel" && args.token === 10));

  press(button("Add installation folder…"));
  await tick();
  assert.match(view.panel.querySelectorAll("li").map((node) => node.textContent).join("\n"), /Symbolic link.*Codex A\/guide/);
  press(button("Cancel"));
  await tick();
  assert.equal(registered, false);
  press(button("Add installation folder…"));
  await tick();
  press(button("Confirm registration"));
  await tick();
  assert.equal(calls.findLast(({ command }) => command === "skills_list").args.targetPath, extra);

  press(button("Sync copy"));
  await tick();
  assert.equal(calls.findLast(({ command }) => command === "skills_prepare").args.request.targetPath, extra);
  const confirm = button("Confirm sync");
  const select = view.panel.querySelectorAll("select")[2];
  select.value = basic;
  select.dispatchEvent(new Event("change"));
  await tick();
  press(confirm);
  assert.equal(calls.filter(({ command }) => command === "skills_commit").length, 1);
});

test("project registrations and confirmations stay in their original tab", async () => {
  globalThis.document = {
    createElement: (tag) => Object.assign(new Element(), { tag }),
    getElementById: () => new Element(),
  };
  globalThis.Option = class { constructor(_label, value) { this.value = value; } };
  const root = "/A/api";
  const custom = root + "/도구 모음/팀 스킬";
  const calls = [];
  let release;
  let registered = false;
  globalThis.window = { __TAURI_INTERNALS__: {
    async invoke(command, args) {
      calls.push({ command, args });
      if (command === "skills_repository") return { path: { Ok: "/repo" }, profile: "personal" };
      if (command === "skills_list") {
        const base = args.id === 1 ? root : "/B/api";
        const defaultPath = base + "/.agents/skills";
        return {
          profile: "Personal", repository: "/repo", revision: 1, diagnostics: [],
          target_path: args.targetPath ?? defaultPath,
          target_paths: registered && args.id === 1 && args.client === "codex" ? [defaultPath, custom] : [defaultPath],
          skills: [{ name: "guide", source: true, install: true }],
        };
      }
      if (command === "skills_preview_target_registration") {
        const result = { token: 10, path: custom, project: root, installations: [], review: [] };
        if (release === null) return new Promise((resolve) => { release = () => resolve(result); });
        return result;
      }
      if (command === "skills_commit" && args.token === 10) registered = true;
      if (command === "skills_prepare") return { token: 11, target_path: args.request.targetPath + "/guide" };
    },
  } };
  const a = createSkillsPanel({ id: 1, path: root }, undefined, undefined, {
    chooseTargetDirectory: async () => custom,
  });
  const b = createSkillsPanel({ id: 2, path: "/B/api" }, undefined, undefined, {
    chooseTargetDirectory: async () => "/B/api/extra",
  });
  const button = (view, text) => view.panel.querySelectorAll("button").find((node) => node.textContent === text);
  const press = (node) => { assert.ok(node); node.dispatchEvent(new Event("click")); };
  const tick = () => new Promise(setImmediate);
  const requests = (name) => calls.filter(({ command }) => command === name);

  await a.refresh();
  release = null;
  press(button(a, "Add installation folder…"));
  await tick();
  a.leave();
  await b.refresh();
  release();
  await tick();
  assert.equal(button(a, "Confirm registration"), undefined);
  assert.equal(requests("skills_cancel").at(-1).args.id, 1);

  await a.refresh();
  press(button(a, "Add installation folder…"));
  await tick();
  const previewText = a.panel.querySelectorAll("p").map((node) => node.textContent).join("\n");
  assert.match(previewText, /Workspace · \/A\/api/);
  assert.match(previewText, /No skills will be installed/);
  press(button(a, "Confirm registration"));
  await tick();
  assert.equal(requests("skills_commit").at(-1).args.id, 1);
  assert.equal(requests("skills_list").at(-1).args.targetPath, custom);
  assert.equal(requests("skills_prepare").length, 0);

  press(button(a, "Install copy"));
  await tick();
  assert.equal(requests("skills_prepare").at(-1).args.request.targetPath, custom);
  const previousConfirm = button(a, "Confirm installation");
  a.leave();
  await b.refresh();
  press(previousConfirm);
  assert.equal(requests("skills_commit").length, 1);
  assert.equal(requests("skills_list").at(-1).args.id, 2);
  assert.equal(requests("skills_list").at(-1).args.targetPath, undefined);
});

test("unregisters the selected folder even when its installations cannot be read", async () => {
  globalThis.document = { createElement: (tag) => Object.assign(new Element(), { tag }) };
  globalThis.Option = class { constructor(_label, value) { this.value = value; } };
  const defaultPath = "/A/api/.claude/skills";
  const additional = "/A/api/extra";
  const calls = [];
  let stored = true;
  let releasePreview;
  globalThis.window = { __TAURI_INTERNALS__: {
    async invoke(command, args) {
      calls.push({ command, args });
      if (command === "skills_repository") return { path: { Ok: "/repo" }, profile: "personal" };
      if (command === "skills_list") return {
        profile: "Personal", repository: "/repo", revision: 1, skills: [],
        target_path: args.targetPath ?? defaultPath,
        target_paths: stored ? [defaultPath, additional] : [defaultPath],
        registered_path: args.targetPath === additional ? "extra" : null,
        target_available: args.targetPath !== additional, diagnostics: [],
      };
      if (command === "skills_preview_target_unregistration") {
        const result = { token: 5, path: additional, project: "/A/api", installations: null,
          unavailable: "Folder is missing.", placements: [] };
        if (releasePreview === null) return new Promise((resolve) => { releasePreview = () => resolve(result); });
        return result;
      }
      if (command === "skills_commit") stored = false;
    },
  } };
  const view = createSkillsPanel({ id: 1, path: "/A/api" }, undefined, undefined, {
    chooseTargetDirectory: async () => null,
  });
  const button = (label) => view.panel.querySelectorAll("button").find((node) => node.textContent === label);
  const press = (node) => { assert.ok(node && !node.disabled); node.dispatchEvent(new Event("click")); };
  const tick = () => new Promise(setImmediate);
  const requests = (name) => calls.filter(({ command }) => command === name);
  const choose = async () => {
    const select = view.panel.querySelectorAll("select")[2];
    select.value = additional;
    select.dispatchEvent(new Event("change"));
    await tick();
  };

  await view.refresh();
  assert.ok(button("Unregister installation folder…")?.hidden);
  await choose();
  assert.equal(button("Recover from backup…").disabled, true);
  releasePreview = null;
  press(button("Unregister installation folder…"));
  await tick();
  view.leave();
  releasePreview();
  await tick();
  assert.equal(button("Confirm unregister"), undefined);
  assert.equal(requests("skills_cancel").at(-1).args.token, 5);
  await view.refresh();
  press(button("Unregister installation folder…"));
  await tick();
  assert.match(view.panel.querySelectorAll("p").map((node) => node.textContent).join("\n"), /Folder is missing/);
  const oldConfirm = button("Confirm unregister");
  press(button("Cancel"));
  await tick();
  press(oldConfirm);
  assert.equal(requests("skills_commit").length, 0);
  press(button("Unregister installation folder…"));
  await tick();
  const { args } = requests("skills_preview_target_unregistration").at(-1);
  assert.equal(args.storedPath, "extra");
  assert.equal(args.request.targetPath, additional);
  press(button("Confirm unregister"));
  await tick();
  assert.equal(stored, false);
  assert.equal(requests("skills_list").at(-1).args.targetPath, undefined);
  assert.ok(button("Unregister installation folder…").hidden);
});
