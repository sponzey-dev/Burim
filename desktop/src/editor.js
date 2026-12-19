import { invoke } from "@tauri-apps/api/core";
import { saveWithConflict } from "./file-dialogs.js";
import { bindMessage, translateTree } from "./i18n.js";
import { isMarkdown, renderMarkdown } from "./markdown.js";
import { bindEditorFind } from "./editor-find.js";
import { searchResultRange } from "./workspace-search.js";

export function createEditor(workspace, opened, report, changed, draft, openFile) {
  const panel = document.createElement("section");
  panel.className = "editor-panel";
  panel.innerHTML = `
    <div class="editor-toolbar">
      <span class="editor-path"></span>
      <span class="editor-state" role="status"></span>
      <button class="editor-mode" type="button" hidden data-i18n="editor.preview">Preview</button>
      <button class="editor-find-open" type="button" data-i18n="editor.find" aria-keyshortcuts="Meta+F">Find</button>
      <button class="editor-save" type="button" data-i18n="ui.save">Save</button>
    </div>
    <div class="editor-source">
      <div class="editor-find" role="search" data-i18n-aria="editor.find" hidden>
        <input type="search" data-i18n-aria="editor.find_query" spellcheck="false">
        <span role="status" aria-atomic="true"></span>
        <button class="editor-find-previous" type="button" data-i18n="editor.find_previous">Previous</button>
        <button class="editor-find-next" type="button" data-i18n="editor.find_next">Next</button>
        <button class="editor-replace-toggle" type="button" aria-expanded="false"
          data-i18n="editor.replace_options">Replace options</button>
        <button class="editor-find-close" type="button" data-i18n-aria="editor.find_close"
          data-i18n-title="editor.find_close">×</button>
        <div class="editor-replace" hidden>
          <input type="text" data-i18n-aria="editor.replace_query" data-i18n-placeholder="editor.replace_query" spellcheck="false">
          <button class="editor-replace-one" type="button" data-i18n="editor.replace_one">Replace</button>
          <button class="editor-replace-all" type="button" data-i18n="editor.replace_all">Replace all</button>
          <span role="status" aria-atomic="true" hidden></span>
        </div>
      </div>
      <div class="editor-text">
        <textarea data-i18n-aria="ui.file_contents" spellcheck="false"></textarea>
        <div class="editor-find-overlay" aria-hidden="true" hidden><div class="editor-find-text"></div></div>
      </div>
    </div>
    <article class="markdown-preview" data-i18n-aria="editor.preview" tabindex="0" hidden></article>
  `;
  translateTree(panel);
  const input = panel.querySelector("textarea");
  const saveButton = panel.querySelector(".editor-save");
  const modeButton = panel.querySelector(".editor-mode");
  const findButton = panel.querySelector(".editor-find-open");
  const source = panel.querySelector(".editor-source");
  const preview = panel.querySelector(".markdown-preview");
  const { path } = opened;
  const ref = { id: workspace.id, documentId: opened.id };
  const base = path.split("/").at(-1);
  panel.querySelector(".editor-path").textContent = path;
  input.value = draft?.text ?? opened.text;
  input.setSelectionRange(draft?.selectionStart ?? 0, draft?.selectionEnd ?? 0);
  const find = bindEditorFind(source, () => invoke("editor_undo_boundary"));
  findButton.onclick = find.open;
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
    source.hidden = findButton.hidden = true;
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
  function showSource() {
    preview.hidden = true;
    source.hidden = findButton.hidden = false;
    bindMessage(modeButton, "editor.preview");
    find.sync();
    focus();
  }
  modeButton.onclick = () => preview.hidden ? showPreview() : showSource();
  function revealSearchResult(hit, query) {
    if (busy || opened.base !== hit.base) return false;
    const range = searchResultRange(input.value, hit, query);
    if (!range) return false;
    if (!preview.hidden) showSource();
    input.focus({ preventScroll: true });
    input.setSelectionRange(range.start, range.end);
    find.revealRange(range);
    return true;
  }
  const dirty = () => retained || opened.text !== input.value;
  const fullPath = () => workspace.path.replace(/\/$/, "") + "/" + path;
  function render() {
    input.readOnly = busy;
    find.updateReplaceActions();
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
      if (input.value !== result.text) {
        input.value = result.text;
        find.sync();
      }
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
  input.oninput = () => { render(); find.sync(); changed(); };
  render();
  if (!modeButton.hidden) showPreview();
  return {
    kind: "editor", panel, path, fullPath, dirty, focus, save, showPreview, busy: () => busy,
    openFind: find.open, revealSearchResult, dispose: find.dispose,
    close: () => invoke("editor_close", ref),
    draft: () => ({
      target: opened.target, base: opened.base, text: input.value,
      selectionStart: input.selectionStart, selectionEnd: input.selectionEnd,
    }),
    name: () => workspace.items.some(i => i.path !== path && i.path?.split("/").at(-1) === base)
      ? path : base,
  };
}
