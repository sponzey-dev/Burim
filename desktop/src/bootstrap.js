import "./style.css";
import { t } from "./i18n.js";

import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";

for (const command of ["undo", "redo"]) {
  void listen(command + "-input", () => {
    const input = document.activeElement;
    if (!input || !input.dispatchEvent(new Event("burim-" + command, { cancelable: true }))) return;
    if (input instanceof HTMLInputElement || input instanceof HTMLTextAreaElement || input.isContentEditable) {
      document.execCommand(command);
    }
  }).catch(console.error);
}

void listen("select-all-input", () => {
  const input = document.activeElement;
  if (!input || !input.dispatchEvent(new Event("burim-select-all", { bubbles: true, cancelable: true }))) return;
  if (input instanceof HTMLInputElement || input instanceof HTMLTextAreaElement) {
    input.select();
  } else if (input.isContentEditable) {
    document.getSelection()?.selectAllChildren(input);
  }
}).catch(console.error);

const label = getCurrentWindow().label;
const startup = label === "about" ? import("./about.js")
  : label.startsWith("skills-") ? import("./skill-window.js") : import("./main.js");
startup.catch((error) => {
  const alert = document.getElementById("error");
  alert.textContent = t("ui.startup_failed", { detail: error });
  alert.hidden = false;
  console.error(error);
}).finally(() => {
  delete document.documentElement.dataset.languageLoading;
});
