import test from "node:test";
import assert from "node:assert/strict";
import { isMarkdown, markdownTarget, renderMarkdown } from "./markdown.js";

test("markdown links are resolved relative to the document and stay in its workspace", () => {
  assert.equal(isMarkdown("guides/README.MARKDOWN"), true);
  assert.equal(isMarkdown("notes.md.txt"), false);
  assert.deepEqual(markdownTarget("docs/intro.md", "../README.md#작업"), {
    path: "README.md", fragment: "작업",
  });
  assert.deepEqual(markdownTarget("docs/intro.md", "#install"), { fragment: "install" });
  assert.deepEqual(markdownTarget("docs/intro.md", "https://example.com/help"),
    { web: "https://example.com/help" });
  for (const target of ["../../secret", "%2e%2e/%2e%2e/secret", "%2fetc/passwd", "file:///private/data",
    "javascript:alert(1)", "/other/README.md", "//example.com/asset.png", "data:text/html,hello"]) {
    assert.equal(markdownTarget("docs/intro.md", target), null, target);
  }
});

test("renders document structure while raw HTML and remote images remain inert", async () => {
  const document = {
    createElement: tag => ({
      tag, children: [], ownerDocument: document,
      append(...children) { this.children.push(...children); },
      setAttribute() {},
      removeAttribute(key) { delete this[key]; },
    }),
  };
  const root = document.createElement("article");
  const images = [];
  const headings = renderMarkdown(root, [
    "# 작업", "# 작업", "", "| A | B |", "| - | - |", "| C | D |", "",
    "```js", "sample()", "```", "", "<script>unsafe</script>", "",
    "![remote](https://example.com/tracker.png) ![local](image.png)", "",
    "[blocked](file:///private/data)", "",
  ].join("\n"), {
    path: "docs/intro.md",
    openLink() { assert.fail("rendering must not navigate"); },
    loadImage(path) { images.push(path); return Promise.resolve(undefined); },
  });
  assert.deepEqual([...headings.keys()], ["작업", "작업-1"]);
  const tags = node => typeof node === "string" ? [] : [node.tag, ...node.children.flatMap(tags)];
  const result = tags(root);
  assert.ok(result.includes("table") && result.includes("pre") && result.includes("img"));
  assert.ok(!result.includes("script") && !result.includes("a"));
  assert.deepEqual(images, ["docs/image.png"]);
});

test("a referenced picture refreshes independently, survives removal and ignores obsolete reads", async () => {
  const images = new Map();
  const document = { createElement: tag => ({
    tag, ownerDocument: document, children: [], append(child) { this.children.push(child); },
    removeAttribute(key) { delete this[key]; },
  }) };
  const root = document.createElement("article");
  const reads = [];
  renderMarkdown(root, "![result](img/test.png) ![copy](img/test.png) ![web](https://example.org/image.png)", {
    path: "docs/link.md", images, loadImage: path => new Promise(resolve => reads.push({ path, resolve })),
  });
  const refresh = images.get("docs/img/test.png");
  assert.equal(typeof refresh, "function");
  assert.equal(images.size, 1);
  const [first, second] = root.children[0].children.filter(child => child.tag === "img");
  assert.equal(reads.length, 1);
  const next = refresh();
  reads[1].resolve("new");
  await next;
  reads[0].resolve("old");
  await Promise.resolve();
  assert.equal(first.src, "new");
  assert.equal(second.src, "new");
  const missing = refresh();
  reads[2].resolve(null);
  await missing;
  assert.equal(first.src, undefined);
  const restored = refresh();
  reads[3].resolve("restored");
  await restored;
  assert.equal(first.src, "restored");
  const obsolete = refresh();
  images.clear();
  reads[4].resolve("other");
  await obsolete;
  assert.equal(first.src, "restored");
});

test("Markdown resolves literal percent files and applies the terminal's web destination rules", () => {
  const resolve = href => markdownTarget("docs/guide.md", href);
  assert.deepEqual(resolve("https://example.org/a(b)?q=1#part"), {web:"https://example.org/a(b)?q=1#part"});
  for (const href of ["https://user:pass@example.org/", "https:///missing", "https://example.org/\npage", "x%00.md", "x%E2%80%AE.md"]) {
    assert.equal(resolve(href), null, href);
  }
  assert.deepEqual(resolve("notes/100%.md"), {path:"docs/notes/100%.md",fragment:""});
  assert.deepEqual(resolve("v2(ko).md#설치-1"), {path:"docs/v2(ko).md",fragment:"설치-1"});
});
