import test from "node:test";
import assert from "node:assert/strict";
import * as dialogs from "./file-dialogs.js";

test("approval is bound to raw disk bytes, preserve manual work across retries", async () => {
  const calls = [];
  const versions = ["one\r\n", "two\r\n"];
  const commit = async change => {
    calls.push(change);
    if (calls.length < 3) return { event:"conflict", disk: versions[calls.length-1] };
    if (calls.length === 3) throw Error("read only");
    return { event:"saved", text:change.text, base:"new" };
  };
  const result = await dialogs.saveWorkspaceFile("A/file", "mine\n", "base\n", commit, state => {
    assert.equal(state.text, "mine\n");
    const { review } = state;
    if (calls.length === 1) {
      review.resolve(review.parts[0], "manual", "첫 결과\n");
    } else {
      assert.equal(state.previous, "첫 결과\n");
      if (calls.length === 2) {
        assert.equal(review.remaining(), 1);
        review.resolve(review.parts[0], "manual", "수정 결과\n");
      } else {
        assert.equal(state.failure.args.detail.message, "read only");
        assert.equal(review.result(), "수정 결과\n");
      }
    }
    return "merge";
  });
  assert.equal(result.text,"수정 결과\n");
  assert.deepEqual(calls.map(c => c.reviewed), [null, ...versions, versions[1]]);
  assert.deepEqual(calls.map(c => c.text), ["mine\n", "첫 결과\n", "수정 결과\n", "수정 결과\n"]);
});

test("cancellation and unresolved review never write, restored unknown base stays manual", async () => {
  for (const [base, decision] of [["old","cancel"],["old","merge"],[null,"cancel"]]) {
    let calls = 0;
    const result = await dialogs.saveWorkspaceFile("a","mine",base, async () => {
      assert.equal(++calls,1);
      return { event:"conflict", disk:"other" };
    }, state => {
      assert.equal(state.review == null, base == null);
      return decision;
    });
    assert.equal(result,null);
    assert.equal(calls,1);
  }
});

test("fallback requires fresh confirmation even when loading the disk", async () => {
  let step = 0;
  const result = await dialogs.saveWorkspaceFile("a","mine",null, async change => {
    if (!step++) return {event:"conflict",disk:"first"};
    assert.equal(change.loadDisk, true);
    if (step === 2) return {event:"conflict",disk:"second"};
    assert.equal(change.reviewed, "second");
    return {event:"saved",text:"second"};
  }, state => {
    assert.equal(state.review, null);
    return "disk";
  });
  assert.equal(result.text,"second");
});
