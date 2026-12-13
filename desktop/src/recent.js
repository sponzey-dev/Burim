import { decorateButton } from "./controls.js";

export function createRecentFolders(getElement, load, openFolder, canOpen, forgetFolder) {
  const button = getElement("recent-toggle");
  const panel = getElement("recent-folders");
  const title = getElement("recent-profile");
  const status = getElement("recent-status");
  const error = getElement("recent-error");
  const list = getElement("recent-list");
  const cancelButton = getElement("recent-cancel");
  let request = 0;
  let busy = false;

  function setBusy(value) {
    busy = value;
    cancelButton.disabled = value;
  }

  function clear() {
    request++;
    title.textContent = "Recent folders";
    status.textContent = panel.hidden ? "" : "Loading…";
    error.hidden = true;
    list.replaceChildren();
  }

  function setError(message) {
    error.textContent = String(message);
    error.hidden = false;
  }

  function close() {
    panel.hidden = true;
    button.setAttribute("aria-expanded", "false");
    clear();
  }

  function cancel() {
    if (busy) return;
    close();
    button.focus();
  }

  async function choose(path, revision, generation) {
    if (busy || generation !== request || !canOpen()) return;
    setBusy(true);
    error.hidden = true;
    try {
      await openFolder(path, revision);
      if (generation === request) close();
    } catch (failure) {
      if (generation === request) setError(failure);
    } finally {
      setBusy(false);
    }
  }

  async function forget(path, revision, generation, index) {
    if (busy || generation !== request || !canOpen()) return;
    setBusy(true);
    error.hidden = true;
    try {
      const result = await forgetFolder(path, revision);
      if (generation !== request) return;
      const actions = render(result, ++request);
      const next = actions[Math.min(index, actions.length - 1)] ?? button;
      next.focus();
    } catch (failure) {
      if (generation === request) setError(`Cannot remove ${path} from recents. ${failure}`);
    } finally {
      setBusy(false);
    }
  }

  function render({ profile, revision, paths }, generation) {
    title.textContent = `${profile} · Recent folders`;
    status.textContent = paths.length ? "" : "No recent folders. Use Open folder to start.";
    list.replaceChildren();
    return paths.map((path, index) => {
      const item = list.ownerDocument.createElement("li");
      const choice = list.ownerDocument.createElement("button");
      choice.className = "workspace";
      choice.textContent = path;
      choice.addEventListener("click", () => choose(path, revision, generation));
      const remove = list.ownerDocument.createElement("button");
      remove.className = "recent-remove";
      decorateButton(remove, "close", `Remove from recents · ${path}`);
      remove.addEventListener("click", () => forget(path, revision, generation, index));
      item.append(choice, remove);
      list.append(item);
      return remove;
    });
  }

  async function refresh() {
    clear();
    if (panel.hidden) return;
    const generation = request;
    try {
      const result = await load();
      if (generation === request) render(result, generation);
    } catch (failure) {
      if (generation !== request) return;
      status.textContent = "";
      setError(failure);
    }
  }

  button.addEventListener("click", () => {
    if (!panel.hidden) {
      cancel();
      return;
    }
    if (!canOpen()) return;
    panel.hidden = false;
    button.setAttribute("aria-expanded", "true");
    void refresh();
  });
  cancelButton.addEventListener("click", cancel);
  panel.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      event.preventDefault();
      cancel();
    }
  });

  return { clear, close, refresh };
}
