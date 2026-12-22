import assert from "node:assert/strict";
import { test } from "node:test";
import { bindTerminalIme } from "./terminal-ime.js";

function fixture() {
  const area = {};
  const document = Object.assign(new EventTarget(), {
    activeElement: area, defaultView: { navigator: { platform: "MacIntel" } },
  });
  const handlers = new Map();
  const sent = [];
  const selections = [];
  let draft = "";
  const dispose = bindTerminalIme({
    textarea: area,
    element: {
      ownerDocument: document,
      addEventListener(type, handler) { handlers.set(type, handler); },
      removeEventListener(type) { handlers.delete(type); },
    },
    input: (text) => sent.push(text),
  }, (text) => { draft = text; }, flushed => selections.push(flushed));
  function emit(type, values = {}) {
    let stopped = false;
    handlers.get(type)?.({ target: area, preventDefault() {}, ...values, stopPropagation() { stopped = true; } });
    return stopped;
  }
  return { emit, sent, selections, draft: () => draft, dispose };
}

test("Command+A and the native Edit menu target the prompt and preserve marked input", () => {
  const { emit, sent, selections } = fixture();
  let prevented = 0;
  const command = { metaKey: true, code: "KeyA", key: "ㅁ", preventDefault: () => { prevented++; } };
  emit("input", { inputType: "insertText", data: "한" });
  assert.ok(emit("keydown", command));
  assert.ok(emit("keydown", { ...command, repeat: true }));
  assert.equal(emit("keydown", { ...command, shiftKey: true }), false);
  assert.ok(emit("burim-select-all"));
  assert.equal(prevented, 2);
  assert.deepEqual(selections, [true, false]);
  assert.deepEqual(sent, ["한"]);
});

test("Command arrows commit a Korean replacement draft before moving to the line boundary", () => {
  const { emit, sent, draft } = fixture();
  emit("input", { inputType: "insertText", data: "ㅎ" });
  emit("input", { inputType: "insertReplacementText", data: "한" });
  let prevented = 0;
  const command = { metaKey: true, preventDefault: () => { prevented += 1; } };
  assert.ok(emit("keydown", { ...command, key: "ArrowLeft", keyCode: 229 }));
  assert.ok(emit("keydown", { ...command, key: "ArrowRight" }));
  assert.equal(emit("keydown", { ...command, shiftKey: true, key: "ArrowLeft" }), false);
  assert.equal(emit("keydown", { key: "ArrowRight" }), false);
  assert.equal(prevented, 2);
  assert.deepEqual(sent, ["한", "\x01", "\x05"]);
  assert.equal(draft(), "");
});

test("WebKit Korean replacements reach the shell as two syllables before Enter", () => {
  const { emit, sent, draft } = fixture();
  const input = (inputType, data) => emit("input", { inputType, data });
  assert.ok(emit("keydown", { keyCode: 82, key: "ㄱ" }));
  assert.ok(emit("keypress", { key: "ㄱ" }));
  assert.ok(input("insertText", "ㅎ"));
  assert.ok(emit("keydown", { keyCode: 229 }));
  assert.ok(input("insertReplacementText", "하"));
  assert.ok(input("insertReplacementText", "한"));
  assert.equal(draft(), "한");
  assert.deepEqual(sent, []);
  assert.ok(input("insertText", "ㄱ"));
  assert.ok(input("insertReplacementText", "그"));
  assert.ok(input("insertReplacementText", "글"));
  assert.deepEqual(sent, ["한"]);
  assert.equal(emit("keydown", { keyCode: 13 }), false);
  assert.deepEqual(sent, ["한", "글"]);
  assert.equal(draft(), "");
});

test("native deletion and blur clear the draft without writing an intermediate character", () => {
  const { emit, sent, draft, dispose } = fixture();
  emit("input", { inputType: "insertText", data: "ㄱ" });
  emit("input", { inputType: "insertReplacementText", data: "간" });
  emit("input", { inputType: "insertReplacementText", data: "가" });
  assert.equal(draft(), "가");
  assert.ok(emit("input", { inputType: "deleteContentBackward" }));
  assert.ok(emit("keydown", { keyCode: 229 }));
  assert.equal(draft(), "");
  emit("input", { inputType: "insertText", data: "ㅇ" });
  emit("blur");
  emit("keydown", { keyCode: 13 });
  assert.deepEqual(sent, []);
  dispose();
  assert.equal(emit("input", { inputType: "insertText", data: "ㅎ" }), false);
});

test("composition events and plain text remain available to xterm", () => {
  const { emit, sent } = fixture();
  emit("compositionstart");
  assert.equal(emit("input", { inputType: "insertText", data: "ㅎ", isComposing: true }), false);
  assert.equal(emit("input", { inputType: "insertCompositionText", data: "に" }), false);
  assert.equal(emit("keydown", { keyCode: 229 }), false);
  assert.equal(emit("keydown", { key: "Meta", keyCode: 91, metaKey: true }), true);
  emit("compositionend");
  assert.equal(emit("input", { inputType: "insertText", data: "A" }), false);
  assert.deepEqual(sent, []);
});

test("changing language keeps WebKit's marked text without submitting a line", () => {
  const textarea = new EventTarget();
  Object.assign(textarea, { value: "한", blur() {}, focus() {} });
  const document = Object.assign(new EventTarget(), { activeElement: textarea, defaultView: {
    CompositionEvent: Event,
  } });
  const element = new EventTarget();
  element.ownerDocument = document;
  const sent = [];
  const dispose = bindTerminalIme({ textarea, element, input: (text) => sent.push(text) }, () => {});
  for (const [type, data] of [["compositionstart", ""], ["compositionupdate", "한"]]) {
    const event = new Event(type);
    Object.defineProperties(event, { target: { value: textarea }, data: { value: data } });
    element.dispatchEvent(event);
  }
  document.dispatchEvent(new Event("burim-language-changed"));
  assert.equal(textarea.value, "");
  assert.deepEqual(sent, ["한"]);
  dispose();
  document.dispatchEvent(new Event("burim-language-changed"));
  assert.deepEqual(sent, ["한"]);
});

test("switching tabs flushes replacement text to the outgoing shell exactly once", () => {
  const textarea = {};
  const document = Object.assign(new EventTarget(), { activeElement: textarea });
  const element = Object.assign(new EventTarget(), { ownerDocument: document });
  const sent = [];
  const dispose = bindTerminalIme({ textarea, element, input: text => sent.push(text) }, () => {});
  for (const [inputType, data] of [["insertText", "ㅎ"], ["insertReplacementText", "한"]]) {
    const event = new Event("input");
    Object.defineProperties(event, {
      target: { value: textarea }, inputType: { value: inputType }, data: { value: data },
    });
    element.dispatchEvent(event);
  }
  const pointer = new Event("pointerdown");
  Object.defineProperty(pointer, "target", { value: { closest: selector => selector.includes(".work-pane") } });
  document.dispatchEvent(pointer);
  document.dispatchEvent(pointer);
  assert.deepEqual(sent, ["한"]);
  dispose();
});

test("pane navigation commits a pending Hangul replacement once before changing PTY", () => {
  const { emit, sent, draft } = fixture();
  emit("input", { inputType: "insertText", data: "ㅎ" });
  emit("input", { inputType: "insertReplacementText", data: "한" });
  emit("burim-pane-leave");
  emit("burim-pane-leave");
  assert.equal(draft(), "");
  assert.deepEqual(sent, ["한"]);
});

test("Command+X cannot flush or delete an unfinished Korean replacement", () => {
  const {emit,draft,sent,dispose}=fixture();
  emit("input",{inputType:"insertText",data:"ㅎ"});
  assert.equal(dispose.hasPendingInput(),true);
  assert.ok(emit("keydown",{code:"KeyX",key:"ㅌ",metaKey:true,preventDefault(){}}));
  assert.equal(draft(),"ㅎ");
  assert.deepEqual(sent,[]);
  emit("input",{inputType:"insertReplacementText",data:"한"});
  emit("burim-pane-leave");
  assert.equal(dispose.hasPendingInput(),false);
  assert.deepEqual(sent,["한"]);
  dispose();
});
