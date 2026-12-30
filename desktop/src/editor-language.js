import { Channel, invoke } from "@tauri-apps/api/core";
import { Prec } from "@codemirror/state";
import { EditorView, keymap } from "@codemirror/view";
import { acceptCompletion, autocompletion, closeCompletion, moveCompletionSelection, selectedCompletion } from "@codemirror/autocomplete";
import { setDiagnostics } from "@codemirror/lint";
import { replaceEdit } from "./editor-code.js";
import { languageSession, offset, position, projectLanguage } from "./language-server.js";
import { bindMessage } from "./i18n.js";

const projects = new WeakMap();

function clientFor(workspace, kind) {
  if (!projects.has(workspace)) projects.set(workspace, new Map());
  const clients = projects.get(workspace);
  if (!clients.has(kind)) clients.set(kind, languageSession(kind, async (documentId, receive) => {
    const id = workspace.id;
    const info = await invoke("language_start", { id, kind, documentId, output: new Channel(receive) });
    const ref = { id, kind, token: info.token };
    return {
      ...info,
      send: packet => invoke("language_send", { ...ref, packet }),
      close: () => { void invoke("language_stop", ref).catch(() => {}); },
    };
  }));
  return clients.get(kind);
}

export function completionItems(result, text, pos, from) {
  const options = [];
  const items = result?.items ?? result;
  if (!Array.isArray(items)) return options;
  // All completion edits must stay on the current line. Compute its start once
  // even when the server offers thousands of symbols near the end of a file.
  const cursor = position(text, pos);
  const lineStart = pos - cursor.character;
  const lineEnd = text.indexOf("\n", pos);
  function local(point) {
    if (point?.line !== cursor.line || !Number.isSafeInteger(point.character)) return null;
    const index = lineStart + point.character;
    if (index < from || index > (lineEnd < 0 ? text.length : lineEnd) ||
        /[\udc00-\udfff]/.test(text[index])) return null;
    return index;
  }
  for (const item of items) {
    if (!item?.label || typeof item.label !== "string" || item.insertTextFormat === 2 ||
        item.command || item.additionalTextEdits?.length) continue;
    const edit = item.textEdit;
    const range = edit?.range ?? edit?.insert;
    const start = edit ? local(range?.start) : from;
    const end = edit ? local(range?.end) : pos;
    const value = edit?.newText ?? item.insertText ?? item.label;
    if (start == null || end == null || start > pos || end < pos || typeof value !== "string" ||
        !/^[\p{L}\p{N}_$]*$/u.test(text.slice(pos, end))) continue;
    options.push({ label: item.label, start, end, text: value });
  }
  return options;
}

export function bindLanguage({ workspace, opened, code, panel, active, openFile, report }) {
  const button = panel.querySelector(".language-state");
  const help = panel.querySelector(".language-help");
  const retry = help.querySelector("button");
  const view = code.view;
  let doc, client, state, jump = 0, focus = 0;
  function status(value) {
    state = value;
    if (value !== "connecting" && value !== "ready") jump++;
    button.hidden = value === "idle";
    button.disabled = ["connecting", "ready"].includes(value);
    bindMessage(button, button.hidden ? null : "language." + value);
    help.hidden = true;
    button.setAttribute("aria-expanded", "false");
  }
  button.onclick = () => {
    help.hidden = !help.hidden;
    button.setAttribute("aria-expanded", String(!help.hidden));
    bindMessage(help.querySelector("span"), "language.help_" + state, {
      install: doc.languageId === "python" ? "npm install -g pyright" : "npm install -g typescript-language-server typescript",
    });
  };
  retry.onclick = () => { if (doc) void client.retry(doc); };

  function diagnostics(items) {
    const owner = doc, version = doc.version;
    queueMicrotask(() => {
      if (doc !== owner || version !== doc.version) return;
      const marks = [];
      for (const item of items) {
        if (![1, 2].includes(item?.severity) || typeof item.message !== "string") continue;
        const from = offset(doc.text, item.range?.start), to = offset(doc.text, item.range?.end);
        if (from == null || to == null || from > to) continue;
        marks.push({ from, to, message: item.message, severity: item.severity === 1 ? "error" : "warning" });
      }
      view.dispatch(setDiagnostics(view.state, marks));
      if (state !== "ready" && state !== "connecting") closeCompletion(view);
    });
  }
  async function complete(context) {
    if (!doc || !active() || view.composing || !context.state.selection.main.empty) return null;
    const word = context.matchBefore(/[\p{L}\p{N}_$]+/u);
    if (!word && !context.matchBefore(/\./)) return null;
    const owner = doc, original = context.state.doc, pos = context.pos;
    const current = () => doc === owner && active() && view.hasFocus && !view.composing && view.state.doc === original &&
      view.state.selection.main.empty && view.state.selection.main.head === pos;
    const result = await client.request(doc, "completion", pos);
    if (context.aborted || !current() || !result) return null;
    const from = word?.from ?? pos;
    const options = completionItems(result, doc.text, pos, from).map(edit => ({
      label: edit.label,
      apply() {
        if (current() && state === "ready") replaceEdit(view, edit);
      },
    }));
    return options.length ? { from, options } : null;
  }
  async function definition(index) {
    const owner = doc, attempt = ++jump, origin = focus;
    const { doc: original, selection } = view.state;
    const current = () => doc === owner && attempt === jump && focus === origin && active() && view.hasFocus &&
      view.state.doc === original && view.state.selection.eq(selection);
    const reply = await client.request(doc, "definition", index);
    if (!current() || state !== "ready") return;
    const location = Array.isArray(reply) ? reply[0] : reply;
    const uri = location?.targetUri ?? location?.uri;
    const point = (location?.targetSelectionRange ?? location?.range)?.start;
    if (!uri || !point) return report({ key: "language.no_definition" });
    const target = await invoke("language_target", { id: workspace.id, uri }).catch(() => null);
    if (!current()) return;
    if (!target) return report({ key: "language.outside" });
    // Mark the departure explicitly even immediately after opening a tab.
    workspace.locations.visit(opened.path, selection.main.head, "cursor");
    const item = target === opened.path ? workspace.active : await openFile(target, current, point);
    if (!item && current()) return report({ key: "language.outside" });
    if (!item || workspace.active !== item || doc !== owner || attempt !== jump) return;
    if (!item.definitionAt?.(point)) report({ key: "language.no_definition" });
  }
  const extension = [
    autocompletion({ override: [complete], selectOnOpen: false, defaultKeymap: false, interactionDelay: 0 }),
    Prec.highest(keymap.of([
      { key: "ArrowDown", run: moveCompletionSelection(true) },
      { key: "ArrowUp", run: moveCompletionSelection(false) },
      { key: "Escape", run: closeCompletion },
      { key: "Enter", run: v => !!selectedCompletion(v.state) && acceptCompletion(v) },
      { key: "F12", run: () => {
        if (!active() || view.composing) return false;
        void definition(view.state.selection.main.head);
        return true;
      } },
    ])),
    Prec.highest(EditorView.domEventHandlers({
      blur() { focus++; },
      mousedown(event) {
        if (!event.metaKey || event.button !== 0 || !active() || view.composing) return false;
        const at = view.posAtCoords({ x: event.clientX, y: event.clientY }, false);
        if (at == null) return false;
        event.preventDefault();
        view.focus();
        void definition(at);
        return true;
      },
    })),
  ];
  function close() {
    if (doc) client.detach(doc);
    doc = undefined;
    jump++;
  }
  function bind() {
    close();
    status("idle");
    const languageId = projectLanguage(opened.path);
    code.language(languageId ? extension : []);
    if (!languageId) return;
    const uri = "file://" + opened.target.split("/").map(encodeURIComponent).join("/");
    client = clientFor(workspace, languageId === "python" ? "python" : "typescript");
    doc = { id: opened.id, uri, languageId, text: code.value, status, diagnostics };
    client.attach(doc);
  }
  bind();
  return {
    change(edited = false) { if (doc) client.change(doc, code.value, edited); },
    save() { if (doc) client.save(doc); },
    moved() {
      view.dispatch(setDiagnostics(view.state, []));
      bind();
    },
    close,
  };
}
