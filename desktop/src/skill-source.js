import { bindMessage, bindText, profileName, renderMessage } from "./i18n.js";
import { confirmDocument, saveWithConflict } from "./file-dialogs.js";

export function createSkillSourceViewer(dialog, invoke) {
  const title = dialog.querySelector("#skill-source-title");
  const context = dialog.querySelector("#skill-source-context");
  const files = dialog.querySelector("#skill-source-file");
  const status = dialog.querySelector("#skill-source-status");
  const text = dialog.querySelector("#skill-source-text");
  const saveButton = dialog.querySelector("#skill-source-save");
  const closeButton = dialog.querySelector("#skill-source-close");
  let source;
  let sourcePath;
  let opened;
  let hasFiles = false;
  let busy = false;

  const dirty = () => Boolean(dialog.open && opened && text.value !== opened.text);
  const fullPath = () => `${sourcePath}/${opened.path}`;

  function render() {
    text.hidden = !opened;
    text.readOnly = busy;
    files.disabled = busy || !hasFiles;
    saveButton.disabled = busy || !dirty();
    closeButton.disabled = busy;
  }

  async function perform(operation) {
    if (!dialog.open || busy) return false;
    busy = true;
    render();
    try {
      return await operation();
    } catch (error) {
      if (dialog.open) bindText(status, () => renderMessage(error));
      return false;
    } finally {
      busy = false;
      render();
    }
  }

  async function readFile(path) {
    bindMessage(status, "source.opening", { path });
    const document = await invoke("skills_source_open", { ...source, path }).catch((error) => {
      throw { key: "editor.open_failed", args: { path, detail: error } };
    });
    if (!dialog.open) return false;
    opened = document;
    files.value = opened.path;
    text.value = opened.text;
    text.wrap = "soft";
    text.scrollTop = 0;
    text.scrollLeft = 0;
    bindText(status, "");
    return true;
  }

  async function save() {
    const result = await saveWithConflict(fullPath(), text.value, (change) => invoke("skills_source_save", {
      documentId: opened.id, ...change,
    }));
    if (!result) return false;
    opened.text = result.text;
    if (text.value !== result.text) text.value = result.text;
    bindMessage(status, "editor.saved");
    return true;
  }

  async function readyToReplace() {
    if (!dirty()) return true;
    const decision = await confirmDocument(fullPath());
    return decision === "discard" || (decision === "save" && await save());
  }

  files.addEventListener("change", () => {
    const next = files.value;
    if (opened) files.value = opened.path;
    void perform(async () => {
      if (await readyToReplace()) await readFile(next);
    });
  });
  text.addEventListener("input", () => {
    bindMessage(status, dirty() ? "editor.modified" : null);
    render();
  });

  const requestClose = () => perform(async () => {
    if (await readyToReplace()) dialog.close();
  });
  saveButton.addEventListener("click", () => perform(save));
  closeButton.addEventListener("click", requestClose);
  dialog.addEventListener("cancel", (event) => {
    event.preventDefault();
    void requestClose();
  });

  async function open(name, { profile, repository, revision }, { path = "SKILL.md", line } = {}) {
    if (dialog.open || busy) return;
    source = { name, repository, revision };
    opened = undefined;
    hasFiles = false;
    title.textContent = name;
    bindText(context, () => `${profileName(profile)} · ${repository}`);
    text.value = "";
    files.replaceChildren();
    bindMessage(status, "source.loading");
    dialog.showModal();
    const ready = await perform(async () => {
      const listing = await invoke("skills_source_files", source);
      if (!dialog.open) return;
      sourcePath = listing.path;
      bindText(context, () => `${profileName(profile)} · ${sourcePath}`);
      for (const path of listing.files) {
        const option = files.ownerDocument.createElement("option");
        option.textContent = path;
        option.value = path;
        files.append(option);
      }
      hasFiles = listing.files.length > 0;
      files.value = "";
      if (!line && !listing.files.includes(path)) {
        bindMessage(status, "source.missing_manifest");
        return;
      }
      return readFile(path);
    });
    if (!ready || !line || !dialog.open) return;
    const lines = text.value.split("\n");
    if (line > lines.length) {
      bindMessage(status, "source.line_unavailable", { line });
      return;
    }
    const offset = lines.slice(0, line - 1).reduce((total, part) => total + part.length + 1, 0);
    text.wrap = "off";
    text.focus();
    text.setSelectionRange(offset, offset);
    const lineHeight = Number.parseFloat(getComputedStyle(text).lineHeight);
    text.scrollTop = Math.max(0, (line - 1) * lineHeight - text.clientHeight / 2);
    bindMessage(status, "source.line", { line });
  }

  return {
    open,
    close() {
      if (dialog.open && !dirty()) dialog.close();
    },
    dirty,
    fullPath,
    busy: () => busy,
    save: () => perform(save),
  };
}
