import test from "node:test";
import assert from "node:assert/strict";
import { ensureSyntaxTree, foldable, matchBrackets, language } from "@codemirror/language";
import { highlightTree } from "@lezer/highlight";
import { codeState } from "./editor-code.js";
import { indentLess, indentMore, insertNewlineAndIndent, undo } from "@codemirror/commands";
import { bracketDecorations, loadSyntax, colors, linePosition, indentation, expandRange } from "./editor-structure.js";

// Each marker must actually have a style at its position, not just a loaded grammar.
function examples(cases) {
  for (const [file, text, ...markers] of cases) {
    test("source colors: " + file, async () => {
      const state = codeState(text, null, await loadSyntax(file, text));
      const spans = [];
      highlightTree(ensureSyntaxTree(state, text.length), colors,
        (from, to, style) => spans.push([from, to, style]));
      let pos = 0;
      const styles = markers.map(marker => {
        const start = text.indexOf(marker, pos);
        assert.ok(start >= 0, marker);
        pos = start + marker.length;
        const span = spans.find(([from, to]) => from <= start && to >= pos);
        assert.ok(span, file + " missing " + marker + " in " + JSON.stringify(spans));
        return span[2];
      });
      assert.equal(new Set(styles).size, markers.length, file);
    });
  }
}

examples([
  ["main.py", 'def run(): return "def" # def', "def", "def", "def"],
  ["run.sh", 'if true; then echo "if"; fi # if', "if", "if", "if"],
  ...["bash", "zsh"].map(ext => ["run." + ext, 'echo $HOME "text" # note', "HOME", "text", "note"]),
  ...["file.yaml", "file.YML"].map(file => [file, 'key: "a#b" # note', "key", "a#b", "note"]),
  ["file.toml", 'key = "a#b" # note', "key", "a#b", "note"],
  ...[".env", "a/.env.local"].map(file => [file, 'export KEY="a#b" # note', "KEY", "a#b", "note"]),
]);

examples([
  ["main.dart", 'void main() { print("ok"); } // note', "void", "ok", "note"],
  ["main.go", 'func main() { print("ok") } // note', "func", "ok", "note"],
  ["query.sql", "SELECT 'SELECT' -- note", "SELECT", "SELECT", "note"],
  ["build/Dockerfile", "FROM alpine:3\n# note", "FROM", "note"],
  ["data.xml", '<item name="value"/>', "item", "name", "value"],
  ["config.ini", "[section]\nkey=value", "section", "key", "value"],
]);

examples([
  ...["c", "h"].map(ext => ["main." + ext, 'char *s = "ok"; // note', "char", "ok", "note"]),
  ...["cpp", "cc", "cxx", "hpp"].map(ext => ["main." + ext, 'namespace N { auto s = "ok"; } // note', "namespace", "ok", "note"]),
  ["main.cs", 'using var item = Open("ok"); // note', "using", "ok", "note"],
  ["Main.java", 'class Main { String s = "ok"; } // note', "class", "ok", "note"],
  ...["kt", "kts"].map(ext => ["main." + ext, 'val s = "ok" // note', "val", "ok", "note"]),
  ["main.swift", 'let s = "ok" // note', "let", "ok", "note"],
  ["main.php", '<?php echo "ok"; // note', "echo", "ok", "note"],
  ["main.rb", 'def run; puts "ok"; end # note', "def", "ok", "note"],
]);

test("only extensionless scripts use a recognized first-line interpreter", async () => {
  const grammar = async (path, text) => codeState(text, null, await loadSyntax(path, text)).facet(language);
  for (const [ext, prefix] of [["py", "/usr/bin/env python3"], ["py", "/usr/bin/python3.12 -u"],
    ["sh", "/bin/sh"], ["bash", "/usr/bin/env bash"], ["zsh", "/bin/zsh"]]) {
    const expected = await grammar("a." + ext, "");
    assert.ok(expected);
    assert.equal(await grammar("a.b/run", "#!" + prefix + "\r\n"), expected);
  }
  for (const text of ["", "echo python3", "x\n#!/bin/bash", "#!/bin/bashful", "#!/bin/echo python3"]) {
    assert.equal(await grammar("run", text), null);
  }
  assert.equal(await grammar("run.txt", "#!/bin/bash"), null);
  assert.equal(await grammar("Dockerfile.txt", ""), null);
  assert.equal(await grammar("run.PY", "#!/bin/bash"), await grammar("run.py", ""));
});

test("local grammars distinguish meaningful tokens and fall back to plain text", async () => {
  for (const [file, text] of [
    ["a.rs", 'fn main() { let s = "fn"; } // fn'],
    ["a.js", 'const x = "const"; // const'],
    ["a.TSX", 'const x = <div title="const"/>; // const'],
    ["a.html", '<div title="div">Hi</div>'],
    ["a.css", 'div { color: "color"; }'],
    ["a.json", '{"prop":"prop"}'],
    ["a.md", '# Title\n\n`code`'],
  ]) {
    const state = codeState(text, null, await loadSyntax(file));
    const classes = new Set();
    highlightTree(ensureSyntaxTree(state, text.length), colors, (_, __, style) => classes.add(style));
    assert.ok(classes.size >= 2, file);
  }
  assert.equal(codeState("text", null, await loadSyntax("a.unknown")).facet(language), null);
});

test("folding and matching ignore misleading braces in strings and comments", async () => {
  const text = 'function f() {\n  if (x) {\n    f("}"); // }\n  }\n}';
  const state = codeState(text, null, await loadSyntax("src/a.ts"));
  ensureSyntaxTree(state, text.length);
  for (const n of [1, 2]) {
    const { from, to } = state.doc.line(n);
    const fold = foldable(state, from, to);
    assert.equal(fold.from, to);
    assert.equal(fold.to, state.doc.line(6 - n).to - 1);
    assert.equal(matchBrackets(state, to - 1, 1).end.from, fold.to);
  }
});

test("logical lines use LF and UTF-16, including wrapped and trailing empty lines", () => {
  const doc = codeState("한😀\n\n" + "x".repeat(1000) + "\n").doc;
  for (const input of ["0", "x", "-1", "1.0", "5", "1e0", ""]) assert.equal(linePosition(doc, input), null);
  assert.deepEqual(["1", "2", "3", "4"].map(s => linePosition(doc, s)), [0, 4, 5, 1006]);
});

test("opening a nested target expands its folds, leaving other folds alone", async () => {
  const { foldEffect, codeFolding, foldedRanges } = await import("@codemirror/language");
  let state = codeState("abcdefghij", null, codeFolding());
  state = state.update({ effects: [[1,6], [2,5], [7,9]].map(([from,to]) => foldEffect.of({from,to})) }).state;
  state = state.update({ effects: expandRange(state, 3, 4) }).state;
  assert.equal(foldedRanges(state).size, 1);
  assert.equal(foldedRanges(state).iter().from, 7);
});

test("indent, dedent and newline follow the file and undo independently", async () => {
  for (const unit of ["  ", "    ", "\t"]) {
    const doc = "function f() {\n" + unit + "x();\n" + unit + "y();\n}\n";
    const view = {
      state: codeState(doc, null, [await loadSyntax("f.ts"), indentation(doc)]),
      dispatch: tr => { view.state = tr.state; },
    };
    const { from } = view.state.doc.line(2);
    const { to } = view.state.doc.line(3);
    view.state = view.state.update({ selection: {anchor: from, head: to} }).state;
    indentMore(view);
    const more = doc.replaceAll("\n" + unit, "\n" + unit.repeat(2));
    assert.equal(view.state.sliceDoc(), more);
    indentLess(view);
    assert.equal(view.state.sliceDoc(), doc);
    undo(view);
    assert.equal(view.state.sliceDoc(), more);
    undo(view);
    view.state = view.state.update({ selection: {anchor: from - 1} }).state;
    insertNewlineAndIndent(view);
    assert.equal(view.state.sliceDoc(), doc.replace("\n", "\n" + unit + "\n"));
    undo(view);
    assert.equal(view.state.sliceDoc(), doc);
  }
});

test("braces in separate strings or comments are not a code pair", async () => {
  for (const [text, count] of [
    ['const a = "{"; const b = "}";', 0],
    ["// {\n// }", 0],
    ["if (true) {", 1],
    ['if (true) { f("}"); }', 2],
  ]) {
    const state = codeState(text, null, await loadSyntax("test.js"));
    const match = matchBrackets(state, text.indexOf("{"), 1);
    const ranges = bracketDecorations(match, state);
    assert.equal(ranges.length, count);
    if (count === 1) assert.equal(ranges[0].value.spec.class, "cm-nonmatchingBracket");
  }
});
