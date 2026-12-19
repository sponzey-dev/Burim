import test from "node:test";
import assert from "node:assert/strict";
import { matchQuickOpenPaths } from "./quick-open.js";

test("lists exact filenames first and sorts paths for ties", () => {
  const paths = ["z/config.ts", "config.ts.bak", "src/config.ts", "src/config-extra.ts",
    "src/한글.md", "nested/\u1112\u1161\u11AB\u1100\u1173\u11AF.md"];
  assert.deepEqual(matchQuickOpenPaths(paths, "CONFIG.TS").paths,
    ["src/config.ts", "z/config.ts", "config.ts.bak"]);
  assert.deepEqual(matchQuickOpenPaths(paths, "src/config").paths, ["src/config-extra.ts", "src/config.ts"]);
  assert.deepEqual(matchQuickOpenPaths(paths, "한글.md").paths,
    ["nested/\u1112\u1161\u11AB\u1100\u1173\u11AF.md", "src/한글.md"]);
  assert.deepEqual(matchQuickOpenPaths(paths, "").paths, []);
  assert.deepEqual(matchQuickOpenPaths(paths, "missing").paths, []);
});

test("a broad match reports when additional paths are available", () => {
  const all = Array.from({ length: 201 }, (_, index) => `src/config-${index}`);
  const result = matchQuickOpenPaths([...all, "z/config"], "config");
  assert.equal(result.paths.length, 200);
  assert.equal(result.paths[0], "z/config");
  assert.equal(result.limited, true);
});
