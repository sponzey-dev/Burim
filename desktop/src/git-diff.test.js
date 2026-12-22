import assert from "node:assert/strict";
import test from "node:test";
import { tags } from "@lezer/highlight";
import { colors } from "./editor-structure.js";
import { diffSyntax, lineTotals } from "./git-diff.js";
import { inlineChanges } from "./git-inline.js";

function inspect(before, after) {
  const block = {before:before.map(text => ({text})), after:after.map(text => ({text}))};
  const pairs = inlineChanges(block);
  return [block.before,block.after].map(lines => lines.map(line => {
    const match = pairs.get(line);
    return match && [match.row, ...match.ranges.map(([a,b]) => line.text.slice(a,b))];
  }));
}

test("inline changes keep distinct runs, graphemes, whitespace and aligned replacements", () => {
  const a = ['retry(3, "기본")','  log("한글👩‍💻")','show(3);'];
  const b = ['retry(5, "빠름")','    log("한글👨‍💻")','extra();','show(9);'];
  assert.deepEqual(inspect(a,b), [
    [[0,"3","기본"],[1,"👩‍💻"],[3,"3"]],
    [[0,"5","빠름"],[1,"  ","👨‍💻"],[2],[3,"9"]],
  ]);
  for (const [old,now,left,right] of [
    ["val=é","val=è",["é"],["è"]], ["aaaa","aaa",["a"],[]],
    ["\tfoo","  foo",["\t"],["  "]], ["<p>","<p>",[],[]], ["","",[],[]],
    ["a","z",[],[]], ["   old","   new",[],[]],
  ]) assert.deepEqual(inspect([old],[now]), [[[0,...left]],[[0,...right]]]);
});

test("inline work is bounded for long lines and bulk edits", () => {
  const long = "a".repeat(80000);
  const bulk = Array(500).fill({text:"hello"});
  for (const before of [[{text:long}],bulk,[]]) {
    const after = before.map(l => ({text:l.text+"!"}));
    assert.equal(inlineChanges({before,after}).size,0);
  }
});

test("version syntax includes omitted context, distinct paths and original shebang", async () => {
  for (const [path,prefix,text,token,tag] of [
    ["old.ts","/*\n"+"a\n".repeat(20),"const a = 2","const",tags.comment],
    ["new.py","","def greet():","def",tags.keyword],
    ["run","#!/bin/sh\n\n",'echo "ok"','"ok"',tags.string],
    ["run","#!/usr/bin/env python3\r\n","# hello","hello",tags.comment],
    ["new.ts","","const a = 2","const",tags.keyword],
  ]) {
    const row = {number:prefix.split("\n").length, text};
    const spans = await diffSyntax(path,prefix+text,[row]);
    const pos = text.indexOf(token);
    assert.ok(spans.get(row)?.some(([a,b,c]) =>
      a <= pos && b >= pos+token.length && c === colors.style([tag])),path);
  }
});

test("no mismatched, unsupported, failed or stale syntax", async () => {
  const row = {number:1, text:"const x=1"};
  const analyze = (path,active,load) => diffSyntax(path,row.text,[row],active,load);
  assert.equal((await analyze("file.unknown")).size,0);
  assert.equal((await analyze("a.ts",()=>true,async()=>{throw Error();})).size,0);
  assert.equal((await analyze("a.ts",()=>false)).size,0);
  assert.equal((await diffSyntax("a.ts","const y=1",[row])).size,0);
});

test("line totals count raw patch lines once and distinguish zero from unavailable", () => {
  const totals = lines => lineTotals({lines});
  const add = {new:1, text:"", ending:"none"}, del = {old:1, text:"", ending:"LF"};
  assert.deepEqual(totals([del,add,{old:50,new:50}]), {added:1,removed:1});
  assert.deepEqual(totals([add,{new:2,text:"abc",ending:"CRLF"}]), {added:2,removed:0});
  assert.deepEqual(totals([del]), {added:0,removed:1});
  assert.deepEqual(totals([]), {added:0,removed:0});
  assert.equal(lineTotals(undefined),null);
});
