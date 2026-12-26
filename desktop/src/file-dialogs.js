import { createReview } from "./file-merge.js";
import { renderMerge } from "./merge-dialog.js";
import { renderMessage, t } from "./i18n.js";

function choose(dialog) {
  dialog.returnValue = "cancel";
  dialog.showModal();
  return new Promise((resolve) => {
    dialog.addEventListener("close", () => resolve(dialog.returnValue), { once: true });
  });
}

export async function confirmAgentInstall(path) {
  const dialog = document.getElementById("agent-install-dialog");
  dialog.querySelector("p").textContent = path;
  return await choose(dialog) === "confirm";
}

export async function confirmCodexRetry(executable) {
  const dialog = document.getElementById("codex-retry-dialog");
  dialog.querySelector("#codex-retry-path").textContent = executable;
  return await choose(dialog) === "confirm";
}

export async function confirmTrash(path, title) {
  const dialog = document.getElementById("tree-trash");
  dialog.querySelector("h2").textContent = title;
  dialog.querySelector("p").textContent = path;
  return await choose(dialog) === "confirm";
}

export function confirmDocument(path, { keep = false, save = true } = {}) {
  const dialog = document.getElementById("unsaved");
  dialog.querySelector("p").textContent = path;
  dialog.querySelector('[value="keep"]').hidden = !keep;
  dialog.querySelector('[value="save"]').hidden = !save;
  return choose(dialog);
}

export async function saveWithConflict(path, text, commit) {
  let reviewed = null;
  let loadDisk = false;
  while (true) {
    const result = await commit({ text, reviewed, loadDisk }).catch((error) => {
      throw { key: "editor.save_failed", args: { path, detail: error } };
    });
    if (result.event === "saved") return result;

    const dialog = document.getElementById("file-conflict");
    dialog.querySelector(".conflict-path").textContent = path;
    dialog.querySelector(".editor-version").textContent = text;
    dialog.querySelector(".disk-version").textContent = result.disk;
    const decision = await choose(dialog);
    if (decision === "cancel") return null;
    reviewed = result.disk;
    loadDisk = decision === "disk";
  }
}

async function askWorkspace({ path, text, original, disk, review, changed, previous, failure }) {
  const dialog = document.getElementById(review ? "file-merge" : "file-conflict");
  const warning = dialog.querySelector(".merge-warning");
  const retained = dialog.querySelector(".merge-previous");
  const prior = retained.querySelector("textarea");
  dialog.querySelector(".conflict-path").textContent = path;
  warning.textContent = [
    failure && renderMessage(failure),
    changed && t("merge.changed"),
    !review && t(original == null ? "merge.no_base" : "merge.large"),
  ].filter(Boolean).join("\n");
  warning.hidden = !warning.textContent;
  retained.hidden = previous == null;
  retained.open = false;
  prior.value = previous ?? "";
  if (!review) {
    dialog.querySelector(".editor-version").textContent = text;
    dialog.querySelector(".disk-version").textContent = disk;
  }
  const decision = choose(dialog);
  const cleanup = review && renderMerge(dialog, review);
  dialog.scrollTop = 0;
  try {
    return await decision;
  } finally {
    cleanup?.();
    prior.value = "";
    retained.hidden = warning.hidden = true;
    if (!review) {
      dialog.querySelector(".editor-version").textContent = "";
      dialog.querySelector(".disk-version").textContent = "";
    }
  }
}

// Never advance the editor's accepted baseline here. Only a successful native
// save/load can do that. The exact raw disk string is the approval token.
export async function saveWorkspaceFile(path, text, original, commit, ask = askWorkspace) {
  let change = { text, reviewed: null, loadDisk: false };
  let state;
  for (;;) {
    try {
      const result = await commit(change);
      if (result.event === "saved") return result;
      state = {
        path, text, original, disk: result.disk, changed: !!state,
        previous: state?.review?.result() ?? state?.previous,
        review: createReview(original, text, result.disk),
      };
    } catch (detail) {
      const failure = { key: "editor.save_failed", args: { path, detail } };
      if (!state) throw failure;
      state.failure = failure;
    }
    const decision = await ask(state);
    const candidate = state.review ? state.review.result() : text;
    if (state.review ? decision !== "merge" || candidate == null
      : decision !== "save" && decision !== "disk") return null;
    change = { text: candidate, reviewed: state.disk, loadDisk: decision === "disk" };
  }
}
