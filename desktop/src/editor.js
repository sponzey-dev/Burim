import { invoke } from "@tauri-apps/api/core";
import { confirmDocument, saveWithConflict } from "./file-dialogs.js";
import { decorateButton, describeButton } from "./controls.js";

export function createEditor(workspace, report) {
  const panel = document.createElement("section");
  panel.className = "editor-panel";
  panel.hidden = true;
  panel.innerHTML = `
    <div class="editor-toolbar">
      <button type="button" data-action="browse">Open file…</button>
      <button type="button" data-action="save" disabled>Save</button>
      <button type="button" data-action="close" disabled>Close file</button>
      <span class="editor-path"></span>
      <span class="editor-state" role="status"></span>
    </div>
    <section class="editor-browser" aria-label="Workspace files" hidden>
      <div class="editor-toolbar"><span class="editor-directory"></span><button type="button" data-action="hide">Cancel</button></div>
      <ul></ul>
    </section>
    <textarea aria-label="File content" spellcheck="false" hidden></textarea>
  `;
  const input = panel.querySelector("textarea");
  const browser = panel.querySelector(".editor-browser");
  const fileList = browser.querySelector("ul");
  const saveButton = panel.querySelector('[data-action="save"]');
  const closeButton = panel.querySelector('[data-action="close"]');
  const browseButton = panel.querySelector('[data-action="browse"]');
  decorateButton(browseButton, "folder", "Open file");
  decorateButton(closeButton, "close", "Close file");
  let opened;
  let busy = false;
  const dirty = () => Boolean(opened && opened.text !== input.value);
  const fullPath = () => `${workspace.path.replace(/\/$/, "")}/${opened?.path ?? ""}`;
  function render() {
    input.hidden = !opened || !browser.hidden;
    input.readOnly = busy;
    saveButton.disabled = busy || !dirty();
    closeButton.disabled = busy || !opened;
    closeButton.hidden = saveButton.hidden = !opened;
    describeButton(closeButton, opened ? `Close file · ${opened.path}` : "Close file");
    browseButton.disabled = busy;
    panel.querySelector(".editor-path").textContent = opened?.path ?? "";
    panel.querySelector(".editor-state").textContent = opened ? (dirty() ? "Modified" : "Saved") : "";
  }
  function focus() {
    if (!panel.hidden && !workspace.panel.hidden && !input.hidden) input.focus();
  }
  async function perform(operation) {
    if (busy) return false;
    busy = true;
    report();
    render();
    try {
      return await operation();
    } catch (error) {
      report(error);
      return false;
    } finally {
      busy = false;
      render();
      focus();
    }
  }
  async function save() {
    const result = await saveWithConflict(fullPath(), input.value, (change) => invoke("editor_save", {
      id: workspace.id, documentId: opened.id, ...change,
    }));
    if (!result) return false;
    opened.text = result.text;
    if (input.value !== result.text) input.value = result.text;
    return true;
  }
  async function readyToReplace() {
    if (!dirty()) return true;
    const decision = await confirmDocument(fullPath());
    return decision === "discard" || (decision === "save" && await save());
  }
  function openFile(path) {
    return perform(async () => {
      if (opened?.path === path) {
        browser.hidden = true;
        return true;
      }
      if (!await readyToReplace()) return false;
      try {
        opened = await invoke("editor_open", { id: workspace.id, path });
      } catch (error) {
        browser.hidden = true;
        throw new Error(`Cannot open ${path}. ${error}`);
      }
      input.value = opened.text;
      input.setSelectionRange(0, 0);
      input.scrollTop = 0;
      browser.hidden = true;
      return true;
    });
  }
  function browse(path = "") {
    return perform(async () => {
      const entries = await invoke("editor_list", { id: workspace.id, path });
      fileList.replaceChildren();
      const add = (label, action) => {
        const row = document.createElement("li");
        const button = document.createElement("button");
        button.type = "button";
        button.textContent = label;
        button.addEventListener("click", action);
        row.append(button);
        fileList.append(row);
      };
      if (path) add("Parent folder", () => browse(path.split("/").slice(0, -1).join("/")));
      for (const entry of entries) {
        const name = entry.path.split("/").at(-1);
        add(entry.directory ? `${name}/` : name, () => (
          entry.directory ? browse(entry.path) : openFile(entry.path)
        ));
      }
      panel.querySelector(".editor-directory").textContent = path || "Workspace files";
      browser.hidden = false;
      (fileList.querySelector("button") ?? browser.querySelector("button")).focus();
    });
  }
  browseButton.addEventListener("click", () => browse());
  saveButton.addEventListener("click", () => perform(save));
  closeButton.addEventListener("click", () => perform(async () => {
    if (!await readyToReplace()) return;
    await invoke("editor_close", { id: workspace.id, documentId: opened.id });
    opened = undefined;
    input.value = "";
    browser.hidden = true;
    browseButton.focus();
  }));
  browser.querySelector("[data-action=hide]").addEventListener("click", () => {
    if (busy) return;
    browser.hidden = true;
    render();
    focus();
  });
  input.addEventListener("input", render);
  panel.addEventListener("keydown", (event) => {
    if (event.metaKey && event.key === "s" && !event.isComposing) {
      event.preventDefault();
      if (dirty()) perform(save);
    }
  });
  return { panel, focus, dirty, fullPath, busy: () => busy, save: () => perform(save) };
}
