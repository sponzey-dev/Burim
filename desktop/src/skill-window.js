import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { createSkillsPanel } from "./skills.js";
import { installIconHints } from "./controls.js";
import { bindMessage, setLocale, t } from "./i18n.js";
import { createSkillDiagnostics } from "./skill-diagnostics.js";

const folder = await invoke("skill_window_context");
const root = document.querySelector("main");
document.body.classList.add("skill-window");
document.querySelector(".sidebar").remove();
const header = document.createElement("header");
const heading = document.createElement("h2");
const path = document.createElement("p");
path.textContent = folder.path;
header.append(heading, path);
root.replaceChildren(header, document.getElementById("error"));
bindMessage(heading, "skills.project_skills");
let receivedLanguage = false;
await listen("language-changed", ({payload}) => {
  receivedLanguage = true;
  setLocale(payload.locale);
});
const language = await invoke("current_language");
if (!receivedLanguage) setLocale(language.locale);
installIconHints();

async function chooseRepository(revision) {
  const path = await open({ directory: true, title: t("ui.repository_choose") });
  if (path) await invoke("skills_choose_repository", { path, revision });
}

const skills = createSkillsPanel(folder, chooseRepository,
  profile => invoke("skills_switch_profile", { profile }), {
    diagnostics: createSkillDiagnostics(document.getElementById("skill-diagnostics-dialog"), invoke),
    chooseTargetDirectory: () => open({
      directory: true, title: t("ui.project_skill_target"), defaultPath: folder.path,
    }),
  });
root.append(skills.panel);
skills.panel.hidden = false;
await listen("skills-context-changed", () => skills.refresh());
await skills.refresh();
