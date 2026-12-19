export function replacementEdit(text, matches, replacement) {
  const changed = matches.filter(({ start, end }) => text.slice(start, end) !== replacement);
  if (!changed.length) return;

  const start = changed[0].start;
  let end = start;
  const pieces = [];
  for (const match of changed) {
    pieces.push(text.slice(end, match.start), replacement);
    end = match.end;
  }
  return { start, end, text: pieces.join(""), count: changed.length };
}

function matchesHistoryStep(from, to, start, removed, inserted) {
  return from.startsWith(removed, start) &&
    to === from.slice(0, start) + inserted + from.slice(start + removed.length);
}

export function bindEditorReplacement(input, separateUndo) {
  const selection = () => [input.selectionStart, input.selectionEnd, input.selectionDirection];
  const applied = [];
  const reverted = [];
  let previous = input.value;

  input.addEventListener("input", event => {
    const current = input.value;
    const undo = event.inputType === "historyUndo";
    const redo = event.inputType === "historyRedo";
    const from = undo ? applied : reverted;
    const step = from.at(-1);

    // WebKit restores the range it replaced. Restore the editor's original
    // selection only when the native history operation matches our edit.
    if (undo && step && input.selectionStart === step.start && input.selectionEnd === step.end &&
        matchesHistoryStep(previous, current, step.start, step.text, step.removed)) {
      reverted.push(from.pop());
      input.setSelectionRange(...step.beforeSelection);
    } else if (redo && step && input.selectionStart === step.start + step.text.length &&
        input.selectionStart === input.selectionEnd &&
        matchesHistoryStep(previous, current, step.start, step.removed, step.text)) {
      applied.push(from.pop());
    } else if (!undo && !redo && current !== previous) {
      reverted.length = 0;
    }
    previous = current;
  });

  return async function apply(edit, stillCurrent) {
    const before = input.value;
    const beforeSelection = selection();
    const removed = before.slice(edit.start, edit.end);
    input.focus({ preventScroll: true });
    input.setSelectionRange(edit.start, edit.end);
    // Keep the staged selection safe while AppKit separates the native undo group.
    const holdSelection = event => event.preventDefault();
    input.addEventListener("beforeinput", holdSelection);
    const separated = await separateUndo().catch(() => false);
    input.removeEventListener("beforeinput", holdSelection);
    const staged = input.value === before && input.selectionStart === edit.start && input.selectionEnd === edit.end;
    if (!separated || !stillCurrent() || !staged || document.activeElement !== input) {
      if (staged) {
        input.setSelectionRange(...beforeSelection);
      }
      return separated ? null : false;
    }
    previous = before;
    // A native edit keeps the browser's regular Undo/Redo and input events.
    const changed = edit.text
      ? document.execCommand("insertText", false, edit.text)
      : document.execCommand("delete");
    if (!changed || input.value === before) {
      input.setSelectionRange(...beforeSelection);
      return false;
    }
    applied.push({ ...edit, removed, beforeSelection });
    return true;
  };
}
