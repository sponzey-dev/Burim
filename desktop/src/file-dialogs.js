function choose(dialog) {
  dialog.returnValue = "cancel";
  dialog.showModal();
  return new Promise((resolve) => {
    dialog.addEventListener("close", () => resolve(dialog.returnValue), { once: true });
  });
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
