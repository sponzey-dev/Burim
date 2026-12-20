import { bindMessage } from "./i18n.js";
import { replaceEdit } from "./editor-code.js";
import { replacementEdit } from "./editor-replace.js";

export const foldAscii = value => value.replace(/[A-Z]/g, letter => letter.toLowerCase());

export function findMatches(text, query) {
  if (!query || query.length > text.length) return [];
  const haystack = foldAscii(text);
  const needle = foldAscii(query);
  const matches = [];
  for (let start = haystack.indexOf(needle); start >= 0; start = haystack.indexOf(needle, start + needle.length)) {
    matches.push({ start, end: start + needle.length });
  }
  return matches;
}

export function nextMatchIndex(index, count, direction) {
  return count ? (index + direction + count) % count : -1;
}

export function bindEditorFind(source, input) {
  const bar = source.querySelector(".editor-find");
  const query = bar.querySelector("input[type=search]");
  const result = bar.querySelector("[role=status]");
  const previous = bar.querySelector(".editor-find-previous");
  const next = bar.querySelector(".editor-find-next");
  const replaceToggle = bar.querySelector(".editor-replace-toggle");
  const replaceRow = bar.querySelector(".editor-replace");
  const replacement = replaceRow.querySelector("input");
  const replaceOne = replaceRow.querySelector(".editor-replace-one");
  const replaceAll = replaceRow.querySelector(".editor-replace-all");
  const activity = replaceRow.querySelector("[role=status]");
  let matches = [];
  let index = -1;
  let composing = false;
  let replacing = false;

  function updateReplaceActions() {
    replaceOne.disabled = replaceAll.disabled = replacing || composing || input.readOnly || index < 0;
  }

  function say(key, values) {
    activity.hidden = !key;
    bindMessage(activity, key, values);
  }

  function display(reveal) {
    const match = matches[index];
    previous.disabled = next.disabled = !match;
    updateReplaceActions();
    if (match) {
      bindMessage(result, "editor.find_position", { current: index + 1, count: matches.length });
    } else {
      bindMessage(result, query.value ? "editor.find_empty" : null);
    }
    input.mark(match, reveal);
  }

  function sync(anchor = input.selectionStart, reveal = false) {
    if (bar.hidden || source.hidden) return;
    matches = findMatches(input.value, query.value);
    index = matches.findIndex(match => match.start >= anchor);
    if (index < 0 && matches.length) index = 0;
    display(reveal);
  }

  function move(direction) {
    index = nextMatchIndex(index, matches.length, direction);
    display(true);
    query.focus({ preventScroll: true });
  }

  async function replace(all) {
    if (replaceRow.hidden || bar.hidden || !source.getClientRects().length ||
        replacing || composing || input.readOnly) return;
    const before = input.value;
    const term = query.value;
    const value = replacement.value;
    const focusedMatch = matches[index];
    const current = findMatches(before, term);
    const targets = all ? current : current.filter(match => match.start === focusedMatch?.start);
    const edit = replacementEdit(before, targets, value);
    if (!edit) {
      say(current.length ? "editor.replace_no_change" : null);
      return;
    }

    replacing = true;
    updateReplaceActions();
    try {
      if (!replaceEdit(input.view, edit)) {
        say("editor.replace_failed");
        return;
      }
      sync(edit.start + edit.text.length, true);
      say("editor.replace_count", { count: edit.count });
    } finally {
      replacing = false;
      updateReplaceActions();
    }
  }

  function close(selectMatch) {
    if (selectMatch && matches[index]) input.reveal(matches[index]);
    bar.hidden = true;
    input.mark(null);
    input.focus();
  }

  for (const field of [query, replacement]) {
    field.addEventListener("compositionstart", () => { composing = true; updateReplaceActions(); });
    field.addEventListener("compositionend", () => {
      composing = false;
      if (field === query) sync(input.selectionStart, true);
      else updateReplaceActions();
    });
    field.addEventListener("blur", () => { composing = false; updateReplaceActions(); });
  }
  query.addEventListener("input", event => {
    say(null);
    if (!composing && !event.isComposing) sync(input.selectionStart, true);
  });
  replacement.addEventListener("input", () => say(null));
  source.addEventListener("keydown", event => {
    if (bar.hidden || composing || event.isComposing || event.keyCode === 229) return;
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      close(!input.view.contentDOM.contains(event.target));
    } else if (event.target === query && event.key === "Enter") {
      event.preventDefault();
      move(event.shiftKey ? -1 : 1);
    }
  });
  previous.onclick = () => move(-1);
  next.onclick = () => move(1);
  replaceToggle.onclick = () => {
    replaceRow.hidden = !replaceRow.hidden;
    replaceToggle.setAttribute("aria-expanded", String(!replaceRow.hidden));
    if (!replaceRow.hidden) replacement.focus({ preventScroll: true });
    else query.focus({ preventScroll: true });
  };
  replaceOne.onclick = () => void replace(false);
  replaceAll.onclick = () => void replace(true);
  bar.querySelector(".editor-find-close").onclick = () => close(true);

  return {
    open() {
      if (source.hidden) return false;
      if (bar.hidden) {
        bar.hidden = false;
        sync(input.selectionStart, true);
      } else if (matches[index]) display(true);
      query.focus({ preventScroll: true });
      query.select();
      return true;
    },
    close() { if (!bar.hidden) close(false); },
    sync,
    updateReplaceActions,
  };
}
