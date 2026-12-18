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
      replaceWith() {},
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
