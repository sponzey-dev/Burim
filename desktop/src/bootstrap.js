import "./style.css";
import { t } from "./i18n.js";

import { getCurrentWindow } from "@tauri-apps/api/window";

const child = getCurrentWindow().label.startsWith("skills-");
(child ? import("./skill-window.js") : import("./main.js")).catch((error) => {
  const alert = document.getElementById("error");
  alert.textContent = t("ui.startup_failed", { detail: error });
  alert.hidden = false;
  console.error(error);
}).finally(() => {
  delete document.documentElement.dataset.languageLoading;
});
