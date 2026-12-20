import { bindMessage, bindText, renderMessage, t } from "./i18n.js";

const searchKey = value => value.normalize("NFC").toLowerCase();
const agentName = agent => agent === "codex" ? "Codex" : "Claude Code";

export function matchConversations(results, input) {
  const query = searchKey(input.trim());
  return results
    .filter(({ workspace, entry }) => [entry.name ?? "", agentName(entry.agent), workspace.name, workspace.path, entry.cwd ?? ""]
      .some(value => searchKey(value).includes(query)))
    .sort((a, b) => Number(b.entry.pinned) - Number(a.entry.pinned) ||
      (b.entry.confirmedAt ?? Number.MIN_SAFE_INTEGER) - (a.entry.confirmedAt ?? Number.MIN_SAFE_INTEGER));
}

export function createConversationQuickOpen(dialog, { listConversations, isOpen, openConversation }) {
  const input = dialog.querySelector("input");
  const list = dialog.querySelector("[role=listbox]");
  const status = dialog.querySelector("[role=status]");
  const loadError = dialog.querySelector("[data-load-error]");
  const openError = dialog.querySelector("[role=alert]");
  let request;
  let matches = [];
  let selected = -1;
  let composing = false;
  const active = current => dialog.open && request === current;

  function select(index, scroll = false) {
    list.children[selected]?.setAttribute("aria-selected", "false");
    selected = index;
    const row = list.children[index];
    if (!row) {
      input.removeAttribute("aria-activedescendant");
      return;
    }
    row.setAttribute("aria-selected", "true");
    input.setAttribute("aria-activedescendant", row.id);
    if (scroll) row.scrollIntoView({ block: "nearest" });
  }

  function showError(error) {
    bindText(openError, error ? () => renderMessage(error) : "");
  }

  async function choose(result, current) {
    if (!result || !active(current) || current.opening) return;
    if (!isOpen(result.workspace)) {
      render(current);
      showError({ key: "error.workspace_closed" });
      return;
    }
    input.readOnly = current.opening = true;
    bindMessage(status, "agent_menu.starting");
    showError();
    try {
      await openConversation(result.workspace, result.entry.agent, true, {
        id: result.entry.id, cwd: result.entry.cwd,
        active: () => active(current),
        close: () => dialog.close(),
        showError,
      });
    } catch (error) {
      if (active(current)) showError(error);
    } finally {
      if (active(current)) {
        input.readOnly = current.opening = false;
        bindMessage(status, null);
      }
    }
  }

  function render(current) {
    matches = matchConversations(current.results.filter(({ workspace }) => isOpen(workspace)), input.value);
    list.replaceChildren();
    selected = -1;
    const failedWithoutResults = current.failures.length > 0 && !current.results.length;
    const message = current.loading ? "conversation_quick_open.loading"
      : matches.length || failedWithoutResults ? null
      : input.value.trim() ? "conversation_quick_open.no_matches" : "conversation_quick_open.empty";
    bindMessage(status, message);
    bindMessage(loadError, current.failures.length ? "conversation_quick_open.partial" : null,
      { projects: current.failures.join(", ") });
    for (const [index, result] of matches.entries()) {
      const { workspace, entry } = result;
      const row = document.createElement("li");
      row.id = `conversation-quick-open-option-${index}`;
      row.setAttribute("role", "option");
      row.setAttribute("aria-selected", "false");
      const name = document.createElement("span");
      bindText(name, () => entry.name || t("conversation_quick_open.unnamed"));
      const detail = document.createElement("small");
      bindText(detail, () => {
        const date = entry.confirmedAt == null ? t("agent_menu.history_legacy")
          : new Date(entry.confirmedAt).toLocaleString(document.documentElement.lang);
        const fields = [agentName(entry.agent), date, entry.id.slice(-8)];
        if (entry.open) fields.push(t("agent_menu.history_open"));
        if (entry.pinned) fields.push(t("conversation_quick_open.pinned"));
        return fields.join(" · ");
      });
      const path = document.createElement("small");
      path.textContent = entry.cwd && entry.cwd !== workspace.path ? `${workspace.path} · ${entry.cwd.slice(workspace.path.length + 1)}` : workspace.path;
      row.append(name, detail, path);
      row.onclick = () => void choose(result, current);
      list.append(row);
    }
    select(matches.length ? 0 : -1);
  }

  function cancel() {
    if (!request || request.opening || composing) return;
    const { origin } = request;
    dialog.close();
    if (origin?.isConnected) origin.focus({ preventScroll: true });
  }

  input.addEventListener("compositionstart", () => { composing = true; });
  input.addEventListener("compositionend", () => {
    composing = false;
    if (active(request)) render(request);
  });
  input.oninput = event => {
    if (!active(request) || composing || event.isComposing) return;
    showError();
    render(request);
  };
  input.onkeydown = event => {
    if (!active(request) || composing || event.isComposing || event.keyCode === 229) return;
    if (event.key === "Escape") {
      event.preventDefault();
      cancel();
    } else if (event.key === "Enter") {
      event.preventDefault();
      void choose(matches[selected], request);
    } else if (matches.length && (event.key === "ArrowDown" || event.key === "ArrowUp")) {
      event.preventDefault();
      const direction = event.key === "ArrowDown" ? 1 : -1;
      select((selected + direction + matches.length) % matches.length, true);
    }
  };
  dialog.addEventListener("cancel", event => {
    event.preventDefault();
    cancel();
  });
  dialog.addEventListener("close", () => {
    if (dialog.open) return;
    request = undefined;
    input.setAttribute("aria-expanded", "false");
  });

  return async function open(workspaces) {
    const current = request = { origin: document.activeElement, results: [], failures: [], loading: true };
    composing = false;
    input.value = "";
    input.readOnly = false;
    showError();
    render(current);
    dialog.showModal();
    input.setAttribute("aria-expanded", "true");
    const loads = await Promise.allSettled(workspaces.map(async workspace => listConversations(workspace)));
    if (!active(current)) return;
    loads.forEach((load, index) => {
      const workspace = workspaces[index];
      if (!isOpen(workspace)) return;
      if (load.status === "fulfilled") {
        if (load.value.partial) current.failures.push(workspace.path);
        for (const entry of load.value.entries) current.results.push({ workspace, entry });
      } else {
        current.failures.push(workspace.path);
      }
    });
    current.loading = false;
    render(current);
  };
}
