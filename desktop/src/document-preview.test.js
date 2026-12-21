import test from "node:test";
import assert from "node:assert/strict";
import { csvRows, jsonTree, fileView, safeSvg } from "./document-preview.js";
test("quoted CSV, BOM, escaped quotes, multiline, empty and inert formulas",()=>{
  assert.deepEqual(csvRows('\ufeff이름,설명,\r\n"한,글","첫 줄\n""둘""",=1+2\r\n'),
    [["이름","설명",""],["한,글",'첫 줄\n"둘"',"=1+2"]]);
  assert.throws(()=>csvRows('a,"bad'));
});
test("JSON preserves exact numeric tokens, nulls, empty and duplicate keys",()=>{
  const tree=jsonTree('{"n":12345678901234567891,"n":[false,null,{},[]]}');
  assert.equal(tree.children[0].value,"12345678901234567891");
  assert.equal(tree.children[1].children[1].value,"null");
  assert.equal(tree.children[1].children[3].children.length,0);
  assert.throws(()=>jsonTree('{"x":1,}'));
});
test("view type and inert SVG source",()=>{
  assert.equal(fileView("dir/X.PDF"),"pdf");
  assert.equal(fileView("a.PNG"),"image");
  assert.equal(fileView("f.txt"),undefined);
  for(const text of ['<!DOCTYPE svg><svg/>','<svg><script/></svg>','<svg><foreignObject/></svg>',
   '<svg onload="bad()"/>','<svg><use href="file:///etc/passwd"/></svg>', '<svg><style>@import "https://example.org"</style></svg>']) {
    assert.equal(safeSvg(text),false,text);
  }
  assert.equal(safeSvg('<svg xmlns="http://www.w3.org/2000/svg"><rect width="5"/></svg>'),true);
});
