import { bindMessage } from "./i18n.js";

export function breadcrumbs(crumbs, workspace, path) {
  crumbs.replaceChildren();
  if (!workspace.locations) { crumbs.textContent = path; return; }
  for (const [label, delta] of [["←",-1],["→",1]]) {
    const button = document.createElement("button");
    button.textContent = label;
    for (const attr of ["title","aria-label"]) bindMessage(button,delta < 0 ? "nav.back" : "nav.next",{},attr);
    button.onclick = () => workspace.navigate(delta);
    crumbs.append(button);
  }
  const parts = path.split("/");
  for (let i = 0; i < parts.length; i++) {
    const button = document.createElement("button");
    const dir = parts.slice(0,i).join("/");
    button.textContent = i ? parts[i-1] : workspace.name;
    button.title = workspace.path + "/" + dir;
    button.onclick = () => workspace.showFolder(dir);
    crumbs.append(button, " › ");
  }
  crumbs.append(parts.at(-1));
}
