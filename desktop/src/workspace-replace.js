import { bindMessage, t } from "./i18n.js";

const eligible = file => !file.reason && file.changes > 0;

export function selectionTotals(files) {
  const available = files.filter(eligible);
  const chosen = available.filter(file => file.selected);
  return { count: chosen.length, changes: chosen.reduce((n, f) => n + f.changes, 0), eligible: available.length };
}

const absolute = (root, path) => root.replace(/\/$/, "") + "/" + path;

export function editState(origin, path, spaces, drafts) {
  const target = absolute(origin.path, path).normalize();
  const same = name => name?.normalize() === target;
  if (drafts.some(d => same(d.draft?.target) || same(d.root ? absolute(d.root, d.path) : d.path))) {
    return { reason: "dirty" };
  }
  const items = [], roots = [];
  for (const space of spaces) {
    const related = target.startsWith(absolute(space.path, "").normalize());
    if (related) {
      if (space.mutating || space.opening.size) return { reason: "busy" };
      roots.push(space);
    }
    for (const item of space.items) {
      if (!["editor", "viewer"].includes(item.kind) ||
          !(same(item.target) || same(absolute(space.path, item.path)))) continue;
      if (item.busy()) return { reason: "busy" };
      if (item.dirty()) return { reason: "dirty" };
      items.push(item);
    }
  }
  return { items, roots };
}

export async function applyFiles({ origin, args, files }, editing, invoke) {
  const result = { args, rows: [], retry: [], saved: 0, skipped: 0, failed: 0, changes: 0 };
  for (const file of files) {
    const state = editing(origin, file.path);
    let reason = state.reason;
    if (!reason) {
      const locked = [];
      try {
        for (const root of state.roots) root.mutating = true;
        for (const item of state.items) {
          item.lockPath(true);
          locked.push(item);
        }
        reason = await invoke("editor_replace_file", { ...args, file });
      } catch {
        reason = "failed";
      } finally {
        for (const root of state.roots) root.mutating = false;
        for (const item of locked) item.lockPath(false);
      }
    }
    result.rows.push({ path: file.path, reason, changes: file.changes });
    if (reason === "saved") {
      result.saved++;
      result.changes += file.changes;
    } else {
      if (reason === "failed") result.failed++;
      else result.skipped++;
      result.retry.push(file.path);
    }
  }
  return result;
}

function node(tag, text) {
  const element = document.createElement(tag);
  if (text !== undefined) element.textContent = text;
  return element;
}

// Diff only one reviewed file at a time. Page by changed lines, even for a
// single file with millions of matches.
function displayDiff(parent, { before, after }) {
  let a = 0, b = 0, line = 0;
  const more = node("button", t("batch.more"));
  function append() {
    more.remove();
    let shown = 0;
    while (a < before.length && shown < 100) {
      let endA = before.indexOf("\n", a), endB = after.indexOf("\n", b);
      if (endA < 0) endA = before.length;
      if (endB < 0) endB = after.length;
      const left = before.slice(a, endA), right = after.slice(b, endB);
      a = endA + 1;
      b = endB + 1;
      line++;
      if (left === right) continue;
      parent.append(node("del", line + " − " + left), node("ins", line + " + " + right));
      shown++;
    }
    if (a < before.length) parent.append(more);
  }
  more.onclick = append;
  append();
}

export function createReplacePanel(panel, invoke, editing, workspace, reset, run) {
  const query = panel.querySelector("input");
  const options = panel.querySelector("details");
  const replacement = options.querySelector("input");
  const preview = options.querySelector("button");
  const dialog = document.getElementById("workspace-replace");
  const body = dialog.querySelector(".replace-files");
  const all = dialog.querySelector("input");
  const status = dialog.querySelector("[role=status]");
  const total = dialog.querySelector("strong");
  const primary = dialog.querySelector(".primary");
  const dismiss = dialog.querySelector(".dismiss");
  let session;
  let revision = 0;
  let expanded;

  function clear() {
    session = expanded = undefined;
    if (dialog.open) dialog.close();
    body.replaceChildren();
    dialog.querySelector(".replace-terms").replaceChildren();
    primary.onclick = null;
    all.onchange = null;
  }

  function header(title, args) {
    bindMessage(dialog.querySelector("h2"), "batch." + title);
    dialog.querySelector(".replace-root").textContent = workspace().path;
    dialog.querySelector(".replace-terms").replaceChildren(node("code", args.query), node("span", "→"),
      node("code", args.replacement || t("batch.delete")));
    bindMessage(status, null);
    bindMessage(total, null);
    bindMessage(dismiss, "ui.cancel");
    all.parentElement.hidden = false;
    primary.hidden = false;
    dialog.querySelector(".replace-scope").hidden = title === "report";
    body.replaceChildren();
    body.scrollTop = 0;
  }

  const reports = new WeakMap();
  const report = panel.querySelector("#replace-report");

  function syncPanel() {
    const result = reports.get(workspace());
    const running = result?.running;
    preview.disabled = !query.value || !!running;
    report.hidden = !result;
    report.disabled = !!running;
    bindMessage(report, running ? "batch.running" : "batch.report");
  }

  function showReport() {
    const result = reports.get(workspace());
    if (!result || result.running) return;
    reset();
    header("report", result.args);
    all.parentElement.hidden = true;
    bindMessage(status, "batch.summary", { ...result, count: result.rows.length });
    for (const row of result.rows) {
      const entry = node("section");
      entry.append(node("b", row.path), node("span", t("batch." + row.reason, row)));
      body.append(entry);
    }
    bindMessage(dismiss, "batch.close");
    primary.hidden = !result.retry.length;
    primary.disabled = false;
    bindMessage(primary, "batch.retry");
    primary.onclick = () => {
      clear();
      options.open = true;
      query.value = result.args.query;
      replacement.value = result.args.replacement;
      reset();
      preview.disabled = true;
      run({ replacement: replacement.value, paths: result.retry });
    };
    dialog.showModal();
  }
  report.onclick = showReport;

  function confirm(current) {
    if (session !== current) return;
    const { origin, args } = current;
    const files = current.files.filter(file => file.selected && eligible(file));
    if (!files.length || workspace() !== origin || reports.get(origin)?.running) return;
    expanded?.close();
    header("confirm", args);
    all.parentElement.hidden = true;
    all.onchange = null;
    for (const file of files) {
      const entry = node("section");
      entry.append(node("b", file.path), node("span", t("batch.changes", file)));
      body.append(entry);
    }
    bindMessage(total, "batch.total", selectionTotals(files));
    bindMessage(primary, "batch.save");
    dismiss.focus();
    primary.onclick = async event => {
      if (event.detail > 1 || current !== session || workspace() !== origin) return;
      primary.disabled = true;
      reports.set(origin, { running: true });
      clear();
      syncPanel();
      const started = revision;
      // WebKit may restore focus asynchronously after closing the dialog.
      // Use actual interaction to decide whether to open the result.
      const watch = new AbortController();
      for (const type of ["pointerdown", "keydown", "blur"]) {
        window.addEventListener(type, () => revision++, { once: true, signal: watch.signal });
      }
      const result = await applyFiles({ origin, args, files }, editing, invoke)
        .finally(() => watch.abort());
      reports.set(origin, result);
      if (workspace() === origin) {
        syncPanel();
        // Returning to a different tab or starting another search must not
        // bring this modal back over the user's new input.
        if (started === revision &&
            !document.querySelector("dialog[open], :popover-open")) showReport();
      }
    };
  }

  function review({ files, skipped }) {
    const origin = workspace();
    const args = { id: origin.id, query: query.value, replacement: replacement.value };
    const current = session = { origin, args, files };
    header("review", args);
    if (skipped) bindMessage(status, "file_search.partial", { count: skipped });
    if (!files.length) body.append(node("p", t("file_search.empty")));
    const boxes = new Map();
    function update() {
      const counts = selectionTotals(files);
      all.disabled = !counts.eligible;
      all.checked = counts.count > 0 && counts.count === counts.eligible;
      all.indeterminate = counts.count > 0 && !all.checked;
      bindMessage(total, "batch.total", counts);
      primary.disabled = !counts.count;
    }
    all.onchange = () => {
      for (const [file, box] of boxes) box.checked = file.selected = eligible(file) && all.checked;
      update();
    };
    for (const file of files) {
      file.reason ||= editing(origin, file.path).reason;
      const row = node("section");
      const box = node("input");
      box.type = "checkbox";
      box.setAttribute("aria-label", file.path);
      boxes.set(file, box);
      box.onchange = () => { file.selected = box.checked; update(); };
      const toggle = node("button", file.path);
      const counts = node("span", t("batch.counts", file));
      const reason = node("small");
      const detail = node("div");
      function sync() {
        box.disabled = !eligible(file);
        toggle.disabled = !file.changes || ["changed", "large", "unavailable"].includes(file.reason);
        toggle.setAttribute("aria-expanded", "false");
        bindMessage(reason, file.reason ? "batch." + file.reason : !file.changes ? "batch.same" : null);
      }
      sync();
      toggle.onclick = async () => {
        const previous = expanded;
        previous?.close();
        if (previous?.toggle === toggle) return;
        const attempt = expanded = { toggle, close() {
          detail.replaceChildren();
          toggle.setAttribute("aria-expanded", "false");
          expanded = undefined;
        }};
        toggle.setAttribute("aria-expanded", "true");
        detail.textContent = t("file_search.loading");
        const diff = await invoke("editor_replace_detail", { ...args, file }).catch(() => null);
        if (current !== session || attempt !== expanded) return;
        detail.replaceChildren();
        if (diff) displayDiff(detail, diff);
        else {
          attempt.close();
          file.reason = "changed";
          file.selected = box.checked = false;
          sync();
          update();
        }
      };
      row.append(box, toggle, counts, reason, detail);
      body.append(row);
    }
    bindMessage(primary, "batch.next");
    primary.onclick = () => confirm(current);
    update();
    dialog.showModal();
  }

  dismiss.onclick = clear;
  dialog.oncancel = event => { event.preventDefault(); clear(); };
  preview.onclick = () => {
    if (!workspace() || !query.value) return;
    reset();
    preview.disabled = true;
    run({ replacement: replacement.value });
  };
  replacement.oninput = reset;
  replacement.onkeydown = event => {
    if (event.key === "Enter" && !event.isComposing && event.keyCode !== 229) preview.click();
  };
  options.ontoggle = () => { if (!options.open) reset(); };
  return {
    review, syncPanel,
    reset() {
      revision++;
      clear();
      if (!workspace()) {
        replacement.value = "";
        options.open = false;
      }
      syncPanel();
    },
  };
}
