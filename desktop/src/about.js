import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { bindMessage, bindText, renderMessage, setLocale, t } from "./i18n.js";
import icon from "../../resources/icons/linux/128x128.png";

const info = await invoke("about_info");
const panel = document.createElement("main");
panel.className = "about-panel";
panel.innerHTML = `
  <img width="64" height="64" alt="">
  <h1></h1>
  <p id="about-version"></p>
  <div class="about-links">
    <a href="https://sponzey.com" data-link="website">sponzey.com</a>
    <a href="https://github.com/sponzey-dev/Burim" data-link="github">GitHub</a>
  </div>
  <p id="error" role="status" hidden></p>`;
panel.querySelector("img").src = icon;
panel.querySelector("h1").textContent = info.name;
bindMessage(panel.querySelector("#about-version"), "about.version", { version: info.version });
const alert = panel.querySelector("#error");
for (const link of panel.querySelectorAll("a[data-link]")) {
  link.addEventListener("click", async (event) => {
    event.preventDefault();
    alert.hidden = true;
    try {
      await invoke("about_open_link", { link: link.dataset.link });
    } catch (error) {
      bindText(alert, () => renderMessage(error));
      alert.hidden = false;
    }
  });
}
document.body.className = "about-window";
document.body.replaceChildren(panel);

function updateLanguage(locale) {
  setLocale(locale);
  return getCurrentWindow().setTitle(t("about.title", { name: info.name }));
}
let languageChanged = false;
await listen("language-changed", ({ payload }) => {
  languageChanged = true;
  void updateLanguage(payload.locale).catch(console.error);
});
const { locale } = await invoke("current_language");
if (!languageChanged) await updateLanguage(locale);
