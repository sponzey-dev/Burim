import { createDirectoryRequest } from "./explorer.js";
import { bindMessage } from "./i18n.js";

const resultLimit = 200;
const comparisonKey = value => value.normalize("NFC").toLowerCase();
const fileName = path => path.slice(path.lastIndexOf("/") + 1);

export function matchQuickOpenPaths(paths, input) {
  const query = comparisonKey(input.trim());
  if (!query) return { paths: [], limited: false };
  const exact = [];
  const partial = [];
  for (const path of paths) {
    if (comparisonKey(fileName(path)) === query) exact.push(path);
    else if (comparisonKey(path).includes(query)) partial.push(path);
  }
  return {
    paths: [...exact.sort(), ...partial.sort()].slice(0, resultLimit),
    limited: exact.length + partial.length > resultLimit,
  };
}

export function createQuickOpen(panel, invoke, openFile) {
  const input = panel.querySelector("input");
  const status = panel.querySelector("[role=status]");
  const alert = panel.querySelector("[role=alert]");
  const list = panel.querySelector("[role=listbox]");
  let workspace;
  let origin;
  let attempt;
  let loading;
  let catalog;
  let selected = -1;
  let composing = false;
  let matches = [];
  const visible = () => panel.matches(":popover-open");
  const load = createDirectoryRequest(() => invoke("editor_quick_open_paths", { id: workspace.id }),
    result => {
      catalog = result;
      loading = false;
      render();
    }, () => {
      loading = false;
      catalog = undefined;
      render();
      bindMessage(alert, "quick_open.list_failed");
    });

  function select(index, scroll = false) {
    list.children[selected]?.setAttribute("aria-selected", "false");
    selected = index;
    const row = list.children[selected];
    if (!row) {
      input.removeAttribute("aria-activedescendant");
      return;
    }
    row.setAttribute("aria-selected", "true");
    input.setAttribute("aria-activedescendant", row.id);
    if (scroll) row.scrollIntoView({ block: "nearest" });
  }

  async function choose(path) {
    if (!path || !visible() || attempt) return;
    const request = attempt = {};
    const current = () => attempt === request && visible();
    bindMessage(alert, null);
    let opened = false;
    try {
      opened = await openFile(workspace, path, current);
    } catch {
      opened = false;
    } finally {
      if (current()) {
        attempt = undefined;
        if (opened) panel.hidePopover();
        else {
          bindMessage(alert, "quick_open.open_failed", { path });
          refresh();
        }
      }
    }
  }

  function render() {
    const result = matchQuickOpenPaths(catalog?.paths ?? [], input.value);
    matches = result.paths;
    list.replaceChildren();
    selected = -1;
    const label = loading ? "quick_open.loading"
      : result.limited ? "quick_open.limited"
      : catalog && input.value.trim() && !matches.length ? "quick_open.empty" : null;
    bindMessage(status, label, { count: matches.length });
    for (const [index, path] of matches.entries()) {
      const row = document.createElement("li");
      row.id = `quick-open-option-${index}`;
      row.setAttribute("role", "option");
      row.setAttribute("aria-selected", "false");
      row.textContent = path;
      row.onclick = () => void choose(path);
      list.append(row);
    }
    select(matches.length ? 0 : -1);
    if (catalog?.skipped && !alert.textContent) bindMessage(alert, "quick_open.partial", { count: catalog.skipped });
  }

  function refresh() {
    loading = true;
    catalog = undefined;
    render();
    void load();
  }

  input.addEventListener("compositionstart", () => { composing = true; });
  input.addEventListener("compositionend", () => {
    composing = false;
    render();
  });
  input.oninput = event => {
    attempt = undefined;
    bindMessage(alert, null);
    if (!composing && !event.isComposing) render();
  };
  input.onkeydown = event => {
    if (composing || event.isComposing || event.keyCode === 229) return;
    if (event.key === "Escape") {
      event.preventDefault();
      const restore = origin;
      panel.hidePopover();
      if (restore?.isConnected) restore.focus({ preventScroll: true });
    } else if (event.key === "Enter") {
      event.preventDefault();
      if (!event.repeat) void choose(matches[selected]);
    } else if (matches.length && (event.key === "ArrowDown" || event.key === "ArrowUp")) {
      event.preventDefault();
      attempt = undefined;
      const direction = event.key === "ArrowDown" ? 1 : -1;
      select((selected + direction + matches.length) % matches.length, true);
    }
  };
  panel.addEventListener("beforetoggle", event => {
    if (event.newState !== "closed") return;
    load.invalidate();
    attempt = workspace = origin = catalog = undefined;
    composing = loading = false;
    input.setAttribute("aria-expanded", "false");
  });
  return {
    open(project) {
      if (visible()) {
        input.focus();
        return;
      }
      origin = document.activeElement;
      workspace = project;
      input.value = "";
      bindMessage(alert, null);
      panel.showPopover();
      input.setAttribute("aria-expanded", "true");
      input.focus();
      refresh();
    },
    close() {
      if (visible()) panel.hidePopover();
    },
  };
}
