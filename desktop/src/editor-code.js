import { Compartment, EditorSelection, EditorState, StateEffect, StateField, Transaction } from "@codemirror/state";
import { Decoration, EditorView, highlightActiveLine, highlightActiveLineGutter, keymap, lineNumbers } from "@codemirror/view";
import { history, historyKeymap, indentWithTab, isolateHistory, redo, selectAll, undo, standardKeymap } from "@codemirror/commands";
import { bracketMatching, foldGutter, syntaxHighlighting } from "@codemirror/language";
import { bracketDecorations, colors, expandRange, indentation, loadSyntax } from "./editor-structure.js";
import { bindMessage } from "./i18n.js";

const matchEffect = StateEffect.define();
const currentMatch = StateField.define({
  create: () => Decoration.none,
  update(value, tr) {
    for (const effect of tr.effects) {
      if (effect.is(matchEffect)) {
        const range = effect.value;
        return range ? Decoration.set([Decoration.mark({ class: "cm-burim-match" })
          .range(range.start, range.end)]) : Decoration.none;
      }
    }
    return tr.docChanged ? Decoration.none : value;
  },
  provide: field => EditorView.decorations.from(field),
});

export function codeState(doc, draft, extensions = []) {
  const clamp = n => Math.max(0, Math.min(doc.length, n ?? 0));
  return EditorState.create({
    doc,
    selection: { anchor: clamp(draft?.selectionStart), head: clamp(draft?.selectionEnd) },
    extensions: [
      history(), currentMatch,
      EditorState.transactionExtender.of(tr => {
        const event = tr.annotation(Transaction.userEvent);
        return ["input", "input.indent", "delete.dedent"].includes(event)
          ? { annotations: isolateHistory.of("full") } : null;
      }),
      extensions,
    ],
  });
}

export function replaceEdit(view, edit) {
  if (view.state.readOnly || view.composing) return;
  const effects = expandRange(view.state, edit.start, edit.end);
  if (effects.length) view.dispatch({ effects });
  view.dispatch({
    changes: { from: edit.start, to: edit.end, insert: edit.text },
    selection: { anchor: edit.start + edit.text.length },
    annotations: [isolateHistory.of("full"), Transaction.userEvent.of("input.replace")],
    scrollIntoView: true,
  });
  return true;
}

function foldMarker(open) {
  const marker = document.createElement("span");
  marker.textContent = open ? "⌄" : "›";
  bindMessage(marker, open ? "editor.fold" : "editor.unfold", {}, "title");
  return marker;
}

export function createCodeEditor(parent, path, text, draft, changed, openLine, leaveEditor, record) {
  const grammar = new Compartment();
  const tools = new Compartment();
  let language = [];
  let revision = 0;
  const lock = new Compartment();
  const locked = busy => [EditorState.readOnly.of(busy), EditorView.editable.of(!busy)];
  function state(doc, selection, busy) {
    return codeState(doc, selection, [
      lock.of(locked(busy)),
      EditorState.tabSize.of(4),
      tools.of(language), grammar.of([]), syntaxHighlighting(colors), bracketMatching({ renderMatch: bracketDecorations }),
      lineNumbers(), foldGutter({ markerDOM: foldMarker }), indentation(doc), highlightActiveLineGutter(), highlightActiveLine(),
      EditorView.lineWrapping,
      EditorView.contentAttributes.of({ spellcheck: "false", autocorrect: "off", autocapitalize: "off" }),
      keymap.of([
        { key: "Escape", run: leaveEditor },
        indentWithTab, ...historyKeymap, ...standardKeymap,
      ]),
    ]);
  }
  const initial = state(draft?.text ?? text, draft, false);
  const view = new EditorView({
    parent, state: initial,
    scrollTo: draft ? EditorView.scrollIntoView(initial.selection.main, { y: "center" }) : undefined,
    dispatchTransactions(trs, view) {
      view.update(trs);
      if (trs.some(tr => tr.docChanged)) {
        changed();
        record?.(view.state.selection.main.head, "edit");
      } else if (trs.some(tr => tr.selection)) {
        record?.(view.state.selection.main.head, trs.some(tr => tr.isUserEvent("select")) ? "cursor" : "jump");
      }
    },
  });
  view.contentDOM.addEventListener("keydown", event => {
    if (event.isComposing || event.keyCode === 229 || view.compositionStarted) {
      // Keep the native IME's default key handling, bypass editor commands.
      event.stopImmediatePropagation();
      return;
    }
    if (event.ctrlKey && !event.altKey && !event.metaKey && !event.shiftKey &&
        event.code === "KeyG" && openLine()) {
      event.preventDefault();
      event.stopImmediatePropagation();
    }
  }, true);
  async function applySyntax(doc) {
    const request = ++revision;
    const syntax = await loadSyntax(path, doc);
    if (request === revision) view.dispatch({ effects: grammar.reconfigure(syntax) });
  }
  void applySyntax(draft?.text ?? text);
  bindMessage(view.contentDOM, "ui.file_contents", {}, "aria-label");
  for (const [name, command] of Object.entries({ "select-all": selectAll, undo, redo })) {
    view.contentDOM.addEventListener("burim-" + name, event => {
      event.preventDefault();
      if (!view.compositionStarted && !view.state.readOnly) command(view);
    });
  }

  function reveal({ start, end }) {
    const selection = EditorSelection.range(start, end);
    const effects = expandRange(view.state, start, end);
    effects.push(EditorView.scrollIntoView(selection, { y: "center" }));
    view.dispatch({ selection, effects });
  }

  return {
    view,
    language(extensions) {
      if (!language.length && !extensions.length) return;
      language = extensions;
      view.dispatch({ effects: tools.reconfigure(language) });
    },
    setPath(next) {
      path = next;
      void applySyntax(view.state.sliceDoc());
    },
    get value() { return view.state.sliceDoc(); },
    get selectionStart() { return view.state.selection.main.from; },
    get selectionEnd() { return view.state.selection.main.to; },
    get readOnly() { return view.state.readOnly; },
    set readOnly(value) {
      if (value !== view.state.readOnly) view.dispatch({ effects: lock.reconfigure(locked(value)) });
    },
    load(doc, selection) {
      // Disk replacement is a new baseline. Undo must never resurrect an earlier disk version.
      const { anchor, head } = view.state.selection.main;
      const { scrollTop, scrollLeft } = view.scrollDOM;
      view.setState(state(doc, selection ?? { selectionStart: anchor, selectionEnd: head }, view.state.readOnly));
      void applySyntax(doc);
      view.scrollDOM.scrollTop = scrollTop;
      view.scrollDOM.scrollLeft = scrollLeft;
    },
    mark(range, scroll) {
      const effects = [matchEffect.of(range)];
      if (range && scroll) {
        effects.push(...expandRange(view.state, range.start, range.end),
          EditorView.scrollIntoView(range.start, { y: "nearest" }));
      }
      view.dispatch({ effects });
    },
    reveal,
    focus: () => view.focus(),
    destroy() { revision++; view.destroy(); },
  };
}
