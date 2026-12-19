import assert from "node:assert/strict";
import test from "node:test";
import xterm from "@xterm/xterm";
import { findTerminalMatches } from "./terminal-find.js";

const { Terminal } = xterm;

function testTerminal(context, options = {}) {
  const terminal = new Terminal({ cols: 8, rows: 3, scrollback: 8, ...options });
  context.after(() => terminal.dispose());
  return terminal;
}

const write = (terminal, text) => new Promise(done => terminal.write(text, done));
const find = (terminal, query) => findTerminalMatches(terminal.buffer.active, terminal.cols, query)
  .map(({ row, column, length }) => [row, column, length]);

test("finds literal ASCII text in the scrollback and viewport without reading styling", async context => {
  const terminal = testTerminal(context, { cols: 30 });
  await write(terminal, "\x1b[31mPermission denied\x1b[0m (1)\r\none\r\ntwo\r\nthree\r\npermission denied");
  assert.equal(terminal.buffer.active.baseY, 2);
  assert.deepEqual(find(terminal, "PERMISSION denied"), [[0, 0, 17], [4, 0, 17]]);
  assert.deepEqual(find(terminal, "(1)"), [[0, 18, 3]]);
  assert.deepEqual(find(terminal, ""), []);
  assert.deepEqual(find(terminal, "[31m"), []);
});

test("joins automatic wraps without adding a space at the wide character margin", async context => {
  const terminal = testTerminal(context);
  await write(terminal, "1234567결제 오류\r\n하드\r\n개행");
  assert.deepEqual(find(terminal, "7결제 오류"), [[0, 6, 12]]);
  assert.deepEqual(find(terminal, "결제 오류"), [[1, 0, 10]]);
  assert.deepEqual(find(terminal, "7 결"), []);
  assert.deepEqual(find(terminal, "하드개행"), []);
});

test("keeps actual spaces at a wrap and uses cell widths for combined characters", async context => {
  const terminal = testTerminal(context);
  await write(terminal, "1234567 결제\r\ne\u0301한글");
  assert.deepEqual(find(terminal, "7 결제"), [[0, 6, 6]]);
  assert.deepEqual(find(terminal, "e\u0301한"), [[2, 0, 3]]);
  assert.deepEqual(find(terminal, "한글"), [[2, 1, 4]]);
});

test("uses only the active buffer after trim, resize, and an alternate screen", async context => {
  const terminal = testTerminal(context, { scrollback: 2 });
  await write(terminal, "old\r\n1\r\n2\r\n3\r\n4\r\n5\r\n결제 오류\r\nnew");
  assert.deepEqual(find(terminal, "old"), []);
  assert.deepEqual(find(terminal, "결제 오류"), [[2, 0, 10]]);
  terminal.resize(12, 3);
  assert.deepEqual(find(terminal, "결제 오류"), [[2, 0, 9]]);
  await write(terminal, "\x1b[?1049h\x1b[Halt-only");
  assert.deepEqual(find(terminal, "결제 오류"), []);
  assert.deepEqual(find(terminal, "alt-only"), [[0, 0, 8]]);
  await write(terminal, "\x1b[?1049l");
  assert.deepEqual(find(terminal, "결제 오류"), [[2, 0, 9]]);
});
