import "./style.css";
import { t } from "./i18n.js";

import { getCurrentWindow } from "@tauri-apps/api/window";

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
