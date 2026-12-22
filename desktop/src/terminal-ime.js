const hangul = /^[\u1100-\u11ff\u3130-\u318f\uac00-\ud7af]$/u;

export function bindTerminalIme(terminal, preview, selectAll = () => {}) {
  const { element, textarea } = terminal;
  const document = element.ownerDocument;
  const mac = document?.defaultView?.navigator?.platform.startsWith("Mac");
  let draft = "";
  let nativeReplacement = false;
  let composing = false;
  let compositionText = "";
  let settling = false;

  function show(text) {
    draft = text;
    preview(draft);
  }

  function commit() {
    if (draft) terminal.input(draft, true);
    show("");
    nativeReplacement = false;
  }

  function onInput(event) {
    if (settling) {
      event.stopPropagation();
      return;
    }
    if (composing || event.isComposing) return;
    const text = event.data ?? "";
    if (event.inputType === "insertText" && hangul.test(text)) {
      commit();
      nativeReplacement = true;
      show(text);
    } else if (nativeReplacement && event.inputType === "insertReplacementText") {
      show(text);
    } else if (nativeReplacement && event.inputType === "deleteContentBackward") {
      show("");
    } else {
      if (draft) commit();
      return;
    }
    // WebKit has already edited the textarea. xterm must not echo the draft.
    event.stopPropagation();
  }

  function isHangulKey(event) {
    return !composing && !event.ctrlKey && !event.metaKey && !event.altKey && hangul.test(event.key);
  }

  function onSelectAll(event) {
    event.preventDefault();
    event.stopPropagation();
    if (event.repeat) return;
    const flushedComposition = Boolean(draft || (composing && compositionText));
    preserveComposition();
    selectAll(flushedComposition);
  }

  function onKeydown(event) {
    if (mac && composing && event.key === "Meta") {
      // Keep xterm from sending marked text when Command is pressed on its own.
      event.stopPropagation();
      return;
    }
    if (mac && event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey) {
      if ((event.code === "KeyX" || (!event.code && event.key?.toLowerCase() === "x")) &&
          (composing || draft || event.isComposing)) {
        event.preventDefault();
        event.stopPropagation();
        return;
      }
      if (event.code === "KeyA" || (!event.code && event.key?.toLowerCase() === "a")) {
        onSelectAll(event);
        return;
      }
      const arrow = event.code || event.key;
      if (arrow === "ArrowLeft" || arrow === "ArrowRight") {
        event.preventDefault();
        event.stopPropagation();
        const wasReplacing = nativeReplacement;
        preserveComposition();
        if (wasReplacing) textarea.value = "";
        // Use the same line-editing commands as Control+A and Control+E.
        terminal.input(arrow === "ArrowLeft" ? "\x01" : "\x05", true);
        return;
      }
    }
    if (isHangulKey(event)) {
      // WebKit can report an ordinary key code before it begins Hangul input.
      // Let the IME process the key instead of letting xterm cancel its default.
      event.stopPropagation();
      return;
    }
    if (!nativeReplacement) return;
    if (event.keyCode === 229) {
      // WebKit emits this after replacing the Hangul draft.
      event.stopPropagation();
    } else if (![16, 17, 18, 20, 91, 92, 93].includes(event.keyCode)) {
      commit();
    }
  }

  const handlers = {
    input: onInput,
    keydown: onKeydown,
    "burim-select-all": onSelectAll,
    "burim-pane-leave": preserveComposition,
    keypress(event) { if (isHangulKey(event)) event.stopPropagation(); },
    compositionstart() { commit(); composing = true; compositionText = ""; },
    compositionupdate(event) { compositionText = event.data ?? ""; },
    compositionend() { composing = false; compositionText = ""; },
    blur() { composing = nativeReplacement = false; show(""); },
  };
  const listeners = Object.entries(handlers).map(([type, handler]) => {
    const listener = (event) => { if (event.target === textarea) handler(event); };
    element.addEventListener(type, listener, true);
    return [type, listener];
  });
  function preserveComposition() {
    if (document.activeElement !== textarea) return;
    if (nativeReplacement) {
      commit();
      return;
    }
    if (!composing) return;

    // AppKit menus can reset marked text without a final composition event.
    // Send the marked text once, then reset WebKit and xterm before input resumes.
    if (compositionText) terminal.input(compositionText, true);
    settling = true;
    textarea.blur();
    textarea.value = "";
    textarea.dispatchEvent(new document.defaultView.CompositionEvent("compositionend", { bubbles: true }));
    textarea.focus({ preventScroll: true });
    settling = false;
  }
  // Pointer focus changes precede click. Flush to the outgoing PTY before
  // WebKit clears the marked text and the next tab becomes active.
  function beforeSwitch(event) {
    if (!element.contains?.(event.target) &&
        event.target.closest?.(".work-pane, .workspace-heading, .split-handle, #work-tabs, #new-terminal, .sidebar button")) preserveComposition();
  }
  document?.addEventListener("pointerdown", beforeSwitch, true);
  document?.addEventListener("burim-language-changed", preserveComposition);
  const dispose = () => {
    document?.removeEventListener("pointerdown", beforeSwitch, true);
    document?.removeEventListener("burim-language-changed", preserveComposition);
    for (const [type, listener] of listeners) element.removeEventListener(type, listener, true);
  };
  dispose.hasPendingInput = () => Boolean(composing || draft || settling);
  return dispose;
}

export function attachTerminalIme(terminal, selectAll) {
  const screen = terminal.element.querySelector(".xterm-screen");
  const draft = document.createElement("span");
  draft.className = "terminal-ime-draft";
  draft.setAttribute("aria-hidden", "true");
  draft.hidden = true;
  screen.append(draft);

  function place() {
    if (draft.hidden) return;
    const { cursorX, cursorY } = terminal.buffer.active;
    const width = screen.clientWidth / terminal.cols;
    const height = screen.clientHeight / terminal.rows;
    draft.style.left = `${Math.min(cursorX, terminal.cols - 2) * width}px`;
    draft.style.top = `${cursorY * height}px`;
    draft.style.lineHeight = `${height}px`;
  }

  const subscription = terminal.onRender(place);
  const unbind = bindTerminalIme(terminal, (text) => {
    draft.textContent = text;
    draft.hidden = !text;
    place();
  }, selectAll);
  return {
    hasPendingInput: unbind.hasPendingInput,
    dispose() {
      unbind();
      subscription.dispose();
      draft.remove();
    },
  };
}
