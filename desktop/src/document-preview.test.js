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

test("HTML page view accepts local project assets, including root and nested references", async () => {
  const { isHtml, pageAsset } = await import("./html-preview.js");
  const { hasPreview } = await import("./document-preview.js");
  for (const path of ["index.html", "docs/한글.HTM", "folder/a.HTML"]) {
    assert.ok(isHtml(path) && hasPreview(path));
    assert.equal(fileView(path), undefined);
  }
  assert.equal(isHtml("index.html.txt"), false);
  const target = src => pageAsset("docs/index.html", src);
  assert.equal(target("../assets/a%20b.png?ts=12"), "assets/a b.png");
  assert.equal(target("theme.css#main"), "docs/theme.css");
  assert.equal(target("/img/한글.png"), "img/한글.png");
  for (const path of ["../../x.png", "%2e%2e/../x.png", "file:///x.png", "//other/a.css",
    "https://other/a.css", "data:text/html,x", "#section"]) assert.equal(target(path), undefined);
});

test("only text documents with a renderer can switch between viewer and editor", async () => {
  const { hasTextPreview } = await import("./document-preview.js");
  for (const path of ["README.md", "A.Markdown", "page.HTM", "index.html", "art.svg", "a.csv", "data.JSON"]) {
    assert.equal(hasTextPreview(path), true, path);
  }
  for (const path of ["note.txt", "dir.md/file", "code.js", "photo.png", "file.pdf", "index.html.bak"]) {
    assert.equal(hasTextPreview(path), false, path);
  }
});
