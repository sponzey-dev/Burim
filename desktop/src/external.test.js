import assert from "node:assert/strict";
import { test } from "node:test";
import { renderExternalActivity } from "./external.js";

test("external activity shows checking, last known rows on failure, and a confirmed empty result", () => {
  const badge = {};
  const status = {};
  const list = { replaceChildren(...rows) { this.rows = rows; } };
  const element = () => ({});
  const details = {};
  const summary = {};
  const panel = { badge, status, list, details, summary };
  renderExternalActivity(panel, "checking", undefined, element);
  assert.match(badge.textContent, /Checking/);
  assert.deepEqual(list.rows, []);

  const row = { agent: "Codex", pid: 20, terminal: "ttys000", state: "last seen" };
  renderExternalActivity(panel, "unavailable", { running: 1, rows: [row] }, element);
  assert.equal(details.hidden, false);
  assert.equal(details.open, true);
  assert.match(status.textContent, /Scan unavailable/);
  assert.match(badge.textContent, /1 last seen/);
  assert.equal(list.rows[0].textContent, "Codex · PID 20 · ttys000 · last seen");

  details.open = false;
  renderExternalActivity(panel, "ready", { running: 1, rows: [{ ...row, state: "running" }] }, element);
  assert.equal(details.open, false);
  assert.equal(list.rows[0].title, "Rename this conversation in the terminal where it is running.");

  renderExternalActivity(panel, "ready", { running: 0, rows: [] }, element);
  assert.equal(badge.hidden, true);
  assert.equal(details.hidden, true);
  assert.equal(status.textContent, "");
  assert.deepEqual(list.rows, []);

  renderExternalActivity(panel, "ready", { running: 0, rows: [{ ...row, state: "Exited" }] }, element);
  assert.equal(badge.hidden, false);
  assert.equal(details.hidden, false);
  assert.equal(details.open, true);
  assert.match(summary.textContent, /recent activity/i);
  assert.match(list.rows[0].textContent, /Exited/);
});
