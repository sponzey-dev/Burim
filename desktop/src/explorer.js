import { invoke } from "@tauri-apps/api/core";
import { bindMessage, renderMessage } from "./i18n.js";

export function fileIcon(name) {
  const dot = name.lastIndexOf(".");
  const extension = dot === -1 ? "" : name.slice(dot + 1).toLowerCase();
  if (/^(c|cpp|css|go|html|java|js|jsx|py|rb|rs|sh|swift|ts|tsx)$/.test(extension)) return "file-code";
  if (/^(md|mdx|rst|txt)$/.test(extension)) return "file-text";
  if (/^(csv|env|gitignore|ini|json|lock|toml|xml|yaml|yml)$/.test(extension)) return "file-data";
  if (/^(gif|ico|jpe?g|png|svg|webp)$/.test(extension)) return "file-image";
  return "file";
}

export function createExplorer(root, id, open) {
  let selected;
  const rows = new Map();
  function mark(path) {
    if (!path) return;
    rows.get(selected)?.removeAttribute("aria-current");
    selected = path;
    rows.get(path)?.setAttribute("aria-current", "true");
  }

  async function load(parent, path, depth) {
    parent.setAttribute("aria-busy", "true");
    try {
      const entries = await invoke("editor_list", { id, path });
      const fragment = document.createDocumentFragment();
      for (const entry of entries.sort((a, b) => Number(b.directory) - Number(a.directory))) {
        const button = document.createElement("button");
        button.className = "tree-row";
        const name = entry.path.split("/").at(-1);
        const icon = document.createElement("span");
        icon.className = `tree-icon ${entry.directory ? "tree-folder" : fileIcon(name)}`;
        icon.setAttribute("aria-hidden", "true");
        const label = document.createElement("span");
        label.className = "tree-label";
        label.textContent = name;
        button.append(icon, label);
        button.title = entry.path;
        button.dataset.path = entry.path;
        rows.set(entry.path, button);
        fragment.append(button);
        if (!entry.directory) {
          button.onclick = () => open(entry.path);
          if (selected === entry.path) mark(selected);
          continue;
        }
        const group = document.createElement("div");
        group.className = "tree-group";
        group.style.setProperty("--tree-depth", depth + 1);
        group.hidden = true;
        fragment.append(group);
        button.setAttribute("aria-expanded", "false");
        button.onclick = () => {
          group.hidden = !group.hidden;
          button.setAttribute("aria-expanded", String(!group.hidden));
          if (!group.hidden && !group.childElementCount && !group.hasAttribute("aria-busy")) {
            void load(group, entry.path, depth + 1);
          }
        };
      }
      if (!entries.length) {
        const empty = document.createElement("p");
        bindMessage(empty, "ui.empty_folder");
        fragment.append(empty);
      }
      parent.replaceChildren(fragment);
    } catch (error) {
      const reason = document.createElement("p");
      reason.textContent = renderMessage(error);
      const retry = document.createElement("button");
      retry.className = "tree-retry";
      bindMessage(retry, "ui.retry_tree", { path: path || "/" });
      retry.onclick = () => {
        retry.disabled = true;
        void load(parent, path, depth);
      };
      parent.replaceChildren(reason, retry);
    } finally {
      parent.removeAttribute("aria-busy");
    }
  }

  root.onkeydown = event => {
    const current = event.target;
    const visible = Array.from(root.querySelectorAll("button")).filter(row => row.clientHeight);
    const index = visible.indexOf(current);
    if (index < 0 || event.isComposing) return;
    const expanded = current.getAttribute("aria-expanded");
    let next;
    switch (event.key) {
      case "ArrowDown": next = visible[index + 1]; break;
      case "ArrowUp": next = visible[index - 1]; break;
      case "ArrowRight":
        if (expanded === "false") current.click();
        else if (expanded) next = current.nextElementSibling.querySelector("button");
        break;
      case "ArrowLeft":
        if (expanded === "true") current.click();
        else if (current.parentElement !== root) next = current.parentElement.previousElementSibling;
        break;
      case "Home": next = visible[0]; break;
      case "End": next = visible.at(-1); break;
      default: return;
    }
    event.preventDefault();
    next?.focus();
  };
  void load(root, "", 0);
  return { mark };
}
