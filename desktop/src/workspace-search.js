import { createReplacePanel } from "./workspace-replace.js";
import { foldAscii } from "./editor-find.js";
import { bindMessage } from "./i18n.js";

export function searchResultRange(text, { line, column }, query) {
  let lineStart = 0;
  for (let number = 1; number < line; number++) {
    const newline = text.indexOf("\n", lineStart);
    if (newline < 0) return null;
    lineStart = newline + 1;
  }
  const start = lineStart + column;
  const end = start + query.length;
  const newline = text.indexOf("\n", lineStart);
  const lineEnd = newline < 0 ? text.length : newline;
  return end <= lineEnd && foldAscii(text.slice(start, end)) === foldAscii(query)
    ? { start, end } : null;
}

export function createSearchRequest(invoke, render) {
  // The native cancellation counter survives a WebView reload.
  let latest = Date.now();
  let pending = false;
  return {
    async run(id, query, preview) {
      const request = ++latest;
      pending = true;
      render("loading");
      try {
        const result = await invoke(preview ? "editor_replace_preview" : "editor_search", { id, query, request, ...preview });
        if (request === latest) render("results", result);
      } catch {
        if (request === latest) render("failed");
      } finally {
        if (request === latest) pending = false;
      }
    },
    invalidate() {
      const request = ++latest;
      if (pending) {
        pending = false;
        void invoke("editor_cancel_search", { request }).catch(() => {});
      }
    },
  };
}

export function createWorkspaceSearch(panel, invoke, navigate, editing) {
  const input = panel.querySelector("input");
  const submit = panel.querySelector("button");
  const status = panel.querySelector("[role=status]");
  const notice = panel.querySelector(".file-search-notice");
  const error = panel.querySelector("[role=alert]");
  const list = panel.querySelector("ul");
  let workspace;
  let query;
  let opening;
  const replace = createReplacePanel(panel, invoke, editing, () => workspace, reset,
    options => request.run(workspace.id, input.value, options));
  const request = createSearchRequest(invoke, (state, result) => {
    if (state !== "loading") replace.syncPanel();
    if (state === "results" && result.files) {
      bindMessage(status, null);
      replace.review(result);
      return;
    }
    list.replaceChildren();
    bindMessage(status, state === "results" ? (result.hits.length ? "file_search.results" : "file_search.empty")
      : `file_search.${state}`, { count: result?.hits.length });
    bindMessage(notice, result?.limited ? "file_search.limited" : null);
    bindMessage(error, result?.skipped ? "file_search.partial" : null, { count: result?.skipped });
    for (const hit of result?.hits ?? []) {
      const row = document.createElement("li");
      const button = document.createElement("button");
      button.type = "button";
      const location = document.createElement("strong");
      const excerpt = document.createElement("span");
      location.textContent = `${hit.path}:${hit.line}`;
      excerpt.textContent = hit.excerpt;
      button.append(location, excerpt);
      button.onclick = async () => {
        if (opening) return;
        const attempt = opening = {};
        const active = () => opening === attempt && panel.isConnected && !panel.hidden && button.isConnected;
        try {
          const opened = await navigate(workspace, hit, query, active);
          if (active() && !opened) bindMessage(error, "file_search.result_changed");
        } catch {
          if (active()) bindMessage(error, "file_search.result_changed");
        } finally {
          if (opening === attempt) opening = undefined;
        }
      };
      row.append(button);
      list.append(row);
    }
  });

  function reset() {
    opening = undefined;
    request.invalidate();
    replace.reset();
    list.replaceChildren();
    bindMessage(status, null);
    bindMessage(notice, null);
    bindMessage(error, null);
    submit.disabled = !input.value;
  }

  function search() {
    if (!workspace || !input.value) return;
    opening = undefined;
    reset();
    query = input.value;
    void request.run(workspace.id, query);
  }

  submit.onclick = search;
  input.oninput = reset;
  input.onkeydown = event => {
    if (event.key === "Enter" && !event.isComposing && event.keyCode !== 229) {
      event.preventDefault();
      search();
    }
  };
  return {
    show(project) {
      workspace = project;
      panel.hidden = false;
      replace.reset();
      input.focus();
    },
    close() {
      workspace = undefined;
      panel.hidden = true;
      input.value = "";
      reset();
    },
  };
}
