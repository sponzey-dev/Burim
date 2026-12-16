import { invoke } from "@tauri-apps/api/core";
import { saveWithConflict } from "./file-dialogs.js";
import { bindMessage, translateTree } from "./i18n.js";

export function createEditor(workspace, opened, report, changed, draft) {
  const panel = document.createElement("section");
  panel.className = "editor-panel";
  panel.innerHTML = `
    <div class="editor-toolbar">
      <span class="editor-path"></span>
      <span class="editor-state" role="status"></span>
      <button type="button" data-i18n="ui.save">Save</button>
    </div>
    <textarea data-i18n-aria="ui.file_contents" spellcheck="false"></textarea>
  `;
  translateTree(panel);
  const input = panel.querySelector("textarea");
  const saveButton = panel.querySelector("button");
  const { path } = opened;
  const ref = { id: workspace.id, documentId: opened.id };
  const base = path.split("/").at(-1);
  panel.querySelector(".editor-path").textContent = path;
  input.value = draft?.text ?? opened.text;
  input.setSelectionRange(draft?.selectionStart ?? 0, draft?.selectionEnd ?? 0);
  let busy = false;
  let retained = Boolean(draft);
  const dirty = () => retained || opened.text !== input.value;
  const fullPath = () => workspace.path.replace(/\/$/, "") + "/" + path;
  function render() {
    input.readOnly = busy;
    saveButton.disabled = busy || !dirty();
    bindMessage(panel.querySelector(".editor-state"), dirty() ? "editor.modified" : "editor.saved");
  }
  function focus() {
    if (input.clientHeight) input.focus({ preventScroll: true });
  }
  async function save() {
    if (busy) return false;
    if (!dirty()) return true;
    busy = true;
    report();
    render();
    try {
      const result = await saveWithConflict(fullPath(), input.value,
        change => invoke("editor_save", { ...ref, ...change }));
      if (!result) return false;
      opened.text = result.text;
      opened.base = result.base;
      retained = false;
      if (input.value !== result.text) input.value = result.text;
      return true;
    } catch (error) {
      report(error);
      return false;
    } finally {
      busy = false;
      render();
      changed();
      focus();
    }
  }
  saveButton.onclick = save;
  input.oninput = () => { render(); changed(); };
  render();
  return {
    kind: "editor", panel, path, fullPath, dirty, focus, save, busy: () => busy,
    close: () => invoke("editor_close", ref),
    draft: () => ({
      target: opened.target, base: opened.base, text: input.value,
      selectionStart: input.selectionStart, selectionEnd: input.selectionEnd,
    }),
    name: () => workspace.items.some(i => i.path !== path && i.path?.split("/").at(-1) === base)
      ? path : base,
  };
}
