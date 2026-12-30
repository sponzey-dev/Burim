import { bindLanguage } from "./editor-language.js";
import { offset } from "./language-server.js";
import { isHtml, renderHtml } from "./html-preview.js";
import { breadcrumbs } from "./breadcrumbs.js";
import { addDocumentRefresh } from "./controls.js";
import { hasPreview, hasTextPreview, renderDocument } from "./document-preview.js";
import { invoke } from "@tauri-apps/api/core";
import { saveWorkspaceFile } from "./file-dialogs.js";
import { bindMessage, bindText, renderMessage, translateTree } from "./i18n.js";
import { isMarkdown, renderMarkdown } from "./markdown.js";
import { linePosition } from "./editor-structure.js";
import { createCodeEditor } from "./editor-code.js";
import { bindEditorFind } from "./editor-find.js";
import { affectsDocument, observeDocument } from "./editor-refresh.js";
import { lineRange } from "./git-review.js";
import { searchResultRange } from "./workspace-search.js";
import { checkpoints } from "./recovery.js";

export function createEditor(workspace, opened, changed, draft, openFile, isVisible, mode) {
  const panel = document.createElement("section");
  panel.className = "editor-panel";
  panel.innerHTML = `
    <div class="editor-toolbar">
      <span class="editor-path"></span>
      <span class="editor-state" role="status"></span>
      <button class="language-state" type="button" aria-expanded="false" hidden></button>
      <span class="recovery-error" role="alert" data-i18n="recovery.write_failed" hidden></span>
      <button class="editor-mode" type="button" hidden data-i18n="editor.preview">Preview</button>
      <button class="editor-browser" type="button" hidden data-i18n="editor.html_browser"></button>
      <button class="editor-line-open" type="button" data-i18n="editor.go_line" aria-keyshortcuts="Control+G">Go to line</button>
      <button class="editor-find-open" type="button" data-i18n="editor.find" aria-keyshortcuts="Meta+F">Find</button>
      <button class="editor-save" type="button" data-i18n="ui.save">Save</button>
    </div>
    <div class="language-help" hidden><span></span><button type="button" data-i18n="language.retry"></button></div>
    <p class="git-line-notice" role="status" hidden></p>
    <div class="editor-source">
      <div class="editor-jump" hidden>
        <input type="text" inputmode="numeric" data-i18n-aria="editor.line_number" spellcheck="false">
        <button type="button" data-i18n="editor.go_line">Go to line</button>
        <span role="status"></span>
        <button type="button" data-i18n-aria="editor.jump_close">×</button>
      </div>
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
      <div class="editor-text"></div>
    </div>
    <article class="markdown-preview" data-i18n-aria="editor.preview" tabindex="0" hidden></article>
  `;
  translateTree(panel);
  const saveButton = panel.querySelector(".editor-save");
  const modeButton = panel.querySelector(".editor-mode");
  const findButton = panel.querySelector(".editor-find-open");
  const browser = panel.querySelector(".editor-browser");
  let openingBrowser = false;
  browser.onclick = async () => {
    if (!isHtml(path) || busy || composing || openingBrowser) return;
    if (dirty()) return report({ key: "editor.html_save_first" });
    openingBrowser = browser.disabled = true;
    lineNotice.hidden = true;
    try {
      await invoke("editor_open_html", { ...ref, base: opened.base });
    } catch (error) {
      report(error);
    } finally {
      openingBrowser = false;
      browser.disabled = busy;
    }
  };
  const source = panel.querySelector(".editor-source");
  const preview = panel.querySelector(".markdown-preview");
  let { path } = opened;
  const ref = { id: workspace.id, documentId: opened.id };
  let base = path.split("/").at(-1);
  const crumbs = panel.querySelector(".editor-path");
  function renderPath() { breadcrumbs(crumbs, workspace, path); }
  renderPath();
  const lineButton = panel.querySelector(".editor-line-open");
  const jump = source.querySelector(".editor-jump");
  const number = jump.querySelector("input");
  const hint = jump.querySelector("[role=status]");
  let checkpoint;
  const code = createCodeEditor(source.querySelector(".editor-text"), path, opened.text, draft, onInput, openLine, leaveEditor,
    (offset, reason) => {
      if (checkpoint && reason !== "edit" && !busy && dirty()) checkpoint.change(true);
      if (workspace.active?.panel === panel && !panel.hidden) workspace.locations?.visit(path, offset, reason);
    });
  const find = bindEditorFind(source, code);
  function leaveEditor() {
    if (!source.querySelector(".editor-find").hidden || composing) return false;
    jump.hidden = true;
    lineButton.focus();
    return true;
  }
  function lineHint(invalid = false) {
    number.setAttribute("aria-invalid", String(invalid));
    bindMessage(hint, invalid ? "editor.line_invalid" : "editor.line_range", { count: code.view.state.doc.lines });
  }
  function openLine() {
    if (source.hidden || composing || busy) return false;
    find.close();
    jump.hidden = false;
    number.value = String(code.view.state.doc.lineAt(code.view.state.selection.main.head).number);
    lineHint();
    number.focus();
    number.select();
    return true;
  }
  function go() {
    const pos = linePosition(code.view.state.doc, number.value.trim());
    if (pos === null) {
      lineHint(true);
      number.focus();
      return;
    }
    jump.hidden = true;
    revealRange({ start: pos, end: pos });
  }
  function cancelJump() { jump.hidden = true; code.focus(); }
  number.oninput = () => lineHint();
  jump.onkeydown = event => {
    if (event.isComposing || event.keyCode === 229) return;
    if (event.key === "Escape" || (event.key === "Enter" && event.target === number)) {
      event.preventDefault();
      if (event.key === "Escape") cancelJump();
      else go();
    }
  };
  jump.querySelector("button").onclick = go;
  jump.querySelector("button:last-child").onclick = cancelJump;
  panel.querySelector(".editor-toolbar").onkeydown = event => {
    if (event.key === "Escape" && !event.isComposing) {
      event.preventDefault();
      focus();
    }
  };
  lineButton.onclick = openLine;
  function openFind() {
    jump.hidden = true;
    return find.open();
  }
  findButton.onclick = openFind;
  let busy = false;
  let retained = Boolean(draft);
  const retainedPath = path;
  async function retireKept() {
    if (!draft) return;
    await invoke("retire_kept_draft", { root: workspace.path, relative: retainedPath, old: draft });
    draft = null;
  }
  let renderedText;
  let headings = new Map();
  const images = new Map();
  const pendingImages = new Set();
  function refreshImages() {
    if (busy || composing || preview.hidden || !isVisible()) return;
    for (const refresh of new Set(Array.from(pendingImages, target => images.get(target)))) void refresh?.();
    pendingImages.clear();
  }
  modeButton.hidden = !hasTextPreview(path);
  function updatePreview() {
    if (renderedText === code.value) return refreshImages();
    images.clear();
    pendingImages.clear();
    preview.replaceChildren();
    preview.classList.toggle("html-preview", isHtml(path));
    try {
      if (isHtml(path)) {
        headings.clear();
        renderHtml(preview, path, code.value, {
          assets: images, bind: bindMessage,
          load: target => invoke(/\.css$/i.test(target) ? "editor_preview_css" : "editor_preview_image",
            { id: workspace.id, path: target }),
        });
        renderedText = code.value;
        return;
      }
      if (hasPreview(path)) {
        headings.clear();
        renderDocument(preview, path, code.value, bindMessage);
        renderedText = code.value;
        return;
      }
      headings = renderMarkdown(preview, code.value, {
        path, images,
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
      renderedText = code.value;
    } catch {
      headings.clear();
      preview.replaceChildren();
      preview.classList.remove("html-preview");
      const error = document.createElement("p");
      bindMessage(error, "editor.preview_failed");
      preview.append(error);
    }
  }
  function showPreview(fragment = "") {
    if (modeButton.hidden) return;
    jump.hidden = true;
    source.hidden = lineButton.hidden = findButton.hidden = true;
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
  function showSource(restoreFocus = true) {
    preview.hidden = true;
    source.hidden = lineButton.hidden = findButton.hidden = false;
    bindMessage(modeButton, isHtml(path) ? "editor.html_page" : "editor.preview");
    find.sync();
    if (restoreFocus) focus();
  }
  modeButton.onclick = () => preview.hidden ? showPreview() : showSource();
  function revealSearchResult(hit, query) {
    if (busy || composing || opened.base !== hit.base) return false;
    const range = searchResultRange(code.value, hit, query);
    if (range) lineNotice.hidden = true;
    return revealRange(range);
  }
  const lineNotice = panel.querySelector(".git-line-notice");
  function report(error) {
    bindText(lineNotice, () => renderMessage(error));
    lineNotice.hidden = false;
  }
  function revealGitLine(line) {
    const range = lineRange(code.value, opened.base, busy || composing || dirty(), line);
    lineNotice.hidden = Boolean(range);
    if (range) revealRange(range);
    else bindMessage(lineNotice, "git.noMatch");
  }
  function revealRange(range) {
    if (!range) return false;
    jump.hidden = true;
    if (!preview.hidden) showSource();
    code.reveal(range);
    code.focus();
    find.sync(range.start);
    return true;
  }
  let saved = retained ? null : code.view.state.doc;
  const dirty = () => retained || !saved.eq(code.view.state.doc);
  const fullPath = () => workspace.path.replace(/\/$/, "") + "/" + path;
  const watchedPaths = [path, opened.target.slice(workspace.path.replace(/\/$/, "").length + 1)];
  const state = panel.querySelector(".editor-state");
  let composing = false;
  const snapshot = () => ({
    target: opened.target, base: opened.base, text: code.value,
    selectionStart: code.selectionStart, selectionEnd: code.selectionEnd,
  });
  const recoveryError = panel.querySelector(".recovery-error");
  checkpoint = checkpoints({
    composing: () => composing,
    read: () => dirty() ? snapshot() : null,
    write: draft => invoke("checkpoint_editor", { ...ref, draft }),
    warn: failed => { recoveryError.hidden = !failed; },
  });
  code.view.contentDOM.addEventListener("blur", checkpoint.flush);
  let diskStatus = null;
  function renderState() {
    state.classList.toggle("warning", Boolean(diskStatus));
    bindMessage(state, diskStatus ? "editor.disk_" + diskStatus
      : dirty() ? "editor.modified" : "editor.saved");
  }
  const language = bindLanguage({
    workspace, opened, code, panel, openFile, report,
    active: () => workspace.active?.panel === panel && !busy && !composing && !source.hidden && isVisible(),
  });
  const disk = observeDocument({
    read: () => invoke("editor_disk", { ...ref, base: opened.base }),
    dirty,
    blocked: () => busy || composing || !isVisible(),
    notice(status) {
      if (diskStatus === status) return;
      diskStatus = status;
      renderState();
    },
    apply({ text, base }) {
      opened.base = base;
      if (opened.text === text) return;
      opened.text = text;
      const previewTop = preview.scrollTop;
      code.load(text);
      language.change();
      if (!jump.hidden) lineHint();
      saved = code.view.state.doc;
      find.sync();
      render();
      preview.scrollTop = previewTop;
    },
  });
  function render() {
    lineNotice.hidden = true;
    code.readOnly = busy;
    browser.hidden = !isHtml(path);
    browser.disabled = busy || openingBrowser;
    find.updateReplaceActions();
    saveButton.disabled = busy || !dirty();
    renderState();
    if (!preview.hidden) updatePreview();
  }
  function focus() {
    if (preview.hidden && source.clientHeight) code.focus();
    else if (preview.clientHeight) preview.focus({ preventScroll: true });
  }
  async function save() {
    if (busy || composing) return false;
    if (!dirty()) return true;
    busy = true;
    disk.invalidate();
    let failure;
    render();
    try {
      await checkpoint.flush();
      const original = retained && !opened.baseMatches ? null : opened.text;
      const result = await saveWorkspaceFile(fullPath(), code.value, original,
        change => invoke("editor_save", { ...ref, base: opened.base, ...change }));
      if (!result) return false;
      opened.text = result.text;
      opened.base = result.base;
      retained = false;
      diskStatus = null;
      if (code.value !== result.text) {
        code.load(result.text);
        find.sync();
      }
      saved = code.view.state.doc;
      language.change();
      language.save();
      await checkpoint.clear();
      try { await retireKept(); } catch (error) { failure = error; }
      return true;
    } catch (error) {
      failure = error;
      return false;
    } finally {
      busy = false;
      disk.resume();
      render();
      changed();
      if (failure) report(failure);
      if (panel.contains(document.activeElement)) focus();
    }
  }
  saveButton.onclick = save;
  async function recover({token, draft: copy}) {
    if (busy || composing || dirty() || opened.target !== copy.target) return false;
    busy = true;
    disk.invalidate();
    render();
    try {
      await checkpoint.flush();
      await invoke("attach_recovery", { ...ref, token });
      // Preserve the old digest even if the file was edited while Burim was down.
      opened.baseMatches = opened.base === copy.base;
      opened.base = copy.base;
      retained = true;
      code.load(copy.text, copy);
      language.change();
      find.sync();
      if (!preview.hidden) showSource();
      return true;
    } finally {
      busy = false;
      render();
      changed();
      disk.check();
    }
  }
  code.view.contentDOM.addEventListener("compositionstart", () => {
    composing = true;
    disk.invalidate();
  });
  code.view.contentDOM.addEventListener("compositionend", () => {
    composing = false;
    language.change(true);
    checkpoint.change();
    disk.resume();
    refreshImages();
  });
  function onInput() {
    if (!composing) language.change(true);
    checkpoint.change();
    render();
    find.sync();
    changed();
    if (diskStatus === "changed" && !dirty()) disk.check();
  }
  render();
  if (mode === "preview" || (!mode && (isMarkdown(path) || isHtml(path)))) showPreview();
  else if (mode === "source") showSource(false);
  const item = {
    kind: "editor", panel, get path() { return path; }, fullPath, dirty, focus, save, showPreview, showSource,
    get target() { return opened.target; },
    busy: () => busy || composing,
    lockPath(value) {
      busy = value;
      if (busy) disk.invalidate();
      render();
      if (!busy) disk.check();
    },
    moved(next) {
      path = opened.path = next;
      base = path.split("/").at(-1);
      opened.target = fullPath();
      if (dirty()) checkpoint.change();
      watchedPaths.splice(0, watchedPaths.length, path);
      renderPath();
      renderedText = undefined;
      code.setPath(path);
      language.moved();
      modeButton.hidden = !hasTextPreview(path);
      browser.hidden = !isHtml(path);
      if (!preview.hidden && modeButton.hidden) showSource(false);
      else if (!preview.hidden) updatePreview();
      else bindMessage(modeButton, isHtml(path) ? "editor.html_page" : "editor.preview");
    },
    openFind, revealSearchResult, revealGitLine,
    canDefine: point => !busy && !composing && offset(code.value, point) != null,
    definitionAt(point) {
      if (busy || composing) return false;
      const start = offset(code.value, point);
      return start != null && revealRange({ start, end: start });
    },
    offset: () => code.view.state.selection.main.head,
    visit(offset) {
      const start = Math.min(offset, code.view.state.doc.length);
      revealRange({start,end:start});
    },
    revealLocation(line, column = 1) {
      const doc = code.view.state.doc;
      if (busy || composing || !Number.isInteger(line) || line < 1 || line > doc.lines) return;
      const { from, to } = doc.line(line);
      const start = Math.min(to, from + Math.max(0, column - 1));
      revealRange({ start, end: start });
    },
    refreshDisk(paths) {
      for (const target of images.keys()) {
        if (!paths || affectsDocument([target], paths)) pendingImages.add(target);
      }
      if (!paths || affectsDocument(watchedPaths, paths)) {
        // A changed source builds a new set of pictures during the disk check.
        return disk.check()?.then(refreshImages);
      }
      refreshImages();
    },
    flushRecovery: checkpoint.flush, recover, retireKept,
    dispose() { language.close(); images.clear(); pendingImages.clear(); checkpoint.dispose(); disk.dispose(); code.destroy(); },
    async close() {
      busy = true;
      render();
      try {
        await checkpoint.flush();
        await retireKept();
        await invoke("editor_close", ref);
      } catch (error) {
        busy = false;
        render();
        disk.resume();
        throw error;
      }
    },
    draft: snapshot,
    name: () => workspace.items.some(i => i.path !== path && i.path?.split("/").at(-1) === base)
      ? path : base,
  };
  addDocumentRefresh(panel.querySelector(".editor-toolbar"), item.refreshDisk);
  return item;
}
