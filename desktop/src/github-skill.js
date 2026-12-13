import { invoke } from "@tauri-apps/api/core";

let nextRequest = 0;

export function findGithubSkill({ repository, revision, profile }) {
  const element = (name) => document.getElementById(`skill-github-${name}`);
  const dialog = element("dialog");
  const url = element("url");
  const find = element("find");
  const choice = element("choice");
  const status = element("status");
  const cancel = element("cancel");
  const confirm = element("import");
  const listeners = new AbortController();
  const options = { signal: listeners.signal };
  let request;
  let saving = false;
  let imported;

  function cancelLookup(token) {
    if (token !== undefined) void invoke("skills_cancel_github", { request: token }).catch(console.error);
  }

  function clearSelection() {
    cancelLookup(request);
    request = undefined;
    element("candidates").hidden = true;
    choice.replaceChildren();
    find.disabled = false;
    confirm.disabled = true;
    status.textContent = "";
  }

  dialog.querySelector("form").addEventListener("submit", async (event) => {
    event.preventDefault();
    if (find.disabled || saving) return;
    clearSelection();
    const token = ++nextRequest;
    request = token;
    find.disabled = true;
    status.textContent = "Finding skills…";
    try {
      const candidates = await invoke("skills_lookup_github", {
        url: url.value.trim(), request: token, repository, revision,
      });
      if (!dialog.open || request !== token) {
        cancelLookup(token);
        return;
      }
      choice.add(new Option("Choose a skill…", ""));
      candidates.forEach((label, index) => choice.add(new Option(label, String(index))));
      if (candidates.length === 1) choice.value = "0";
      confirm.disabled = choice.value === "";
      element("candidates").hidden = false;
      status.textContent = "";
      choice.focus();
    } catch (error) {
      if (!dialog.open || request !== token) return;
      clearSelection();
      status.textContent = String(error);
    } finally {
      if (dialog.open && request === token) find.disabled = false;
    }
  }, options);

  url.addEventListener("input", clearSelection, options);
  choice.addEventListener("change", () => {
    confirm.disabled = choice.value === "";
  }, options);
  confirm.addEventListener("click", async () => {
    if (request === undefined || choice.value === "" || saving) return;
    saving = true;
    url.disabled = find.disabled = choice.disabled = cancel.disabled = confirm.disabled = true;
    status.textContent = "Importing skill…";
    try {
      imported = await invoke("skills_import_github", { request, candidate: Number(choice.value) });
      dialog.close();
    } catch (error) {
      clearSelection();
      status.textContent = String(error);
      url.disabled = false;
      url.focus();
    } finally {
      saving = false;
      url.disabled = choice.disabled = cancel.disabled = false;
    }
  }, options);
  cancel.addEventListener("click", () => dialog.close(), options);
  dialog.addEventListener("cancel", (event) => {
    if (saving) event.preventDefault();
  }, options);

  element("destination").textContent = `${profile === "work" ? "Work" : "Personal"} · ${repository}`;
  url.value = "";
  clearSelection();
  return new Promise((resolve) => {
    dialog.addEventListener("close", () => {
      listeners.abort();
      clearSelection();
      resolve(imported);
    }, { once: true });
    dialog.showModal();
  });
}
