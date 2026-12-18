import { invoke } from "@tauri-apps/api/core";
import { saveWithConflict } from "./file-dialogs.js";
import { bindMessage, translateTree } from "./i18n.js";
import { isMarkdown, renderMarkdown } from "./markdown.js";

export function createEditor(workspace, opened, report, changed, draft, openFile) {
  const panel = document.createElement("section");
  panel.className = "editor-panel";
  panel.innerHTML = `
    <div class="editor-toolbar">
      <span class="editor-path"></span>
      <span class="editor-state" role="status"></span>
      <button class="editor-mode" type="button" hidden data-i18n="editor.preview">Preview</button>
      <button class="editor-save" type="button" data-i18n="ui.save">Save</button>
    </div>
    <textarea data-i18n-aria="ui.file_contents" spellcheck="false"></textarea>
    <article class="markdown-preview" data-i18n-aria="editor.preview" tabindex="0" hidden></article>
  `;
  translateTree(panel);
  const input = panel.querySelector("textarea");
  const saveButton = panel.querySelector(".editor-save");
  const modeButton = panel.querySelector(".editor-mode");
  const preview = panel.querySelector(".markdown-preview");
  const { path } = opened;
  const ref = { id: workspace.id, documentId: opened.id };
  const base = path.split("/").at(-1);
  panel.querySelector(".editor-path").textContent = path;
  input.value = draft?.text ?? opened.text;
  input.setSelectionRange(draft?.selectionStart ?? 0, draft?.selectionEnd ?? 0);
  let busy = false;
  let retained = Boolean(draft);
  let renderedText;
  let headings = new Map();
  modeButton.hidden = !isMarkdown(path);
  function updatePreview() {
    if (renderedText === input.value) return;
    preview.replaceChildren();
    try {
      headings = renderMarkdown(preview, input.value, {
        path,
        loadImage: target => invoke("editor_preview_image", { id: workspace.id, path: target }),
        openLink: async target => {
          try {
            if (target.web) await invoke("editor_preview_open_web", { url: target.web });
            else if (target.path) {
              const item = await openFile(target.path);
              item?.showPreview?.(target.fragment);
            } else showPreview(target.fragment);
          } catch (error) {
            report(error);
          }
        },
      });
      renderedText = input.value;
    } catch {
      headings.clear();
      preview.replaceChildren();
      const error = document.createElement("p");
      bindMessage(error, "editor.preview_failed");
      preview.append(error);
    }
  }
  function showPreview(fragment = "") {
    if (modeButton.hidden) return;
    input.hidden = true;
    preview.hidden = false;
    bindMessage(modeButton, "editor.source");
    updatePreview();
    focus();
    if (fragment) {
      const heading = headings.get(fragment);
      if (heading) heading.scrollIntoView({ block: "start" });
      else report({ key: "editor.preview_heading_missing", args: { heading: fragment } });
    }
  }
  modeButton.onclick = () => {
    if (preview.hidden) showPreview();
    else {
      preview.hidden = true;
      input.hidden = false;
      bindMessage(modeButton, "editor.preview");
      focus();
    }
  };
  const dirty = () => retained || opened.text !== input.value;
  const fullPath = () => workspace.path.replace(/\/$/, "") + "/" + path;
  function render() {
    input.readOnly = busy;
    saveButton.disabled = busy || !dirty();
    bindMessage(panel.querySelector(".editor-state"), dirty() ? "editor.modified" : "editor.saved");
    if (!preview.hidden) updatePreview();
  }
  function focus() {
    const visible = preview.hidden ? input : preview;
    if (visible.clientHeight) visible.focus({ preventScroll: true });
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
  if (!modeButton.hidden) showPreview();
  return {
    kind: "editor", panel, path, fullPath, dirty, focus, save, showPreview, busy: () => busy,
    close: () => invoke("editor_close", ref),
    draft: () => ({
      target: opened.target, base: opened.base, text: input.value,
      selectionStart: input.selectionStart, selectionEnd: input.selectionEnd,
    }),
    name: () => workspace.items.some(i => i.path !== path && i.path?.split("/").at(-1) === base)
      ? path : base,
  };
}
