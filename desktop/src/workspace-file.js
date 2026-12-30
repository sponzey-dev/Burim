import { fileView, hasTextPreview } from "./document-preview.js";

// Only explicit tree and picker choices may delegate to macOS. Restoration,
// navigation, drag and drop, and document links continue to call openFile.
export async function openSelectedFile(workspace, path, active, invoke, openTab) {
  if (!active() || workspace.mutating || workspace.opening.has(path)) return false;
  const revision = ++workspace.lastOpen;
  const current = () => active() && revision === workspace.lastOpen;
  const args = { id: workspace.id, path };
  workspace.opening.set(path, false);
  try {
    const [expected, destination] = await invoke("inspect_workspace_file", args);
    if (!current()) return false;
    const internal = destination === "editor" || workspace.items.some(item => item.path === path) ||
      (destination === "application" && (fileView(path) || hasTextPreview(path)));
    if (!internal) {
      const result = await invoke("open_terminal_file", { ...args, expected });
      return current() && (result === "application" || result === "finder");
    }
  } catch (error) {
    if (current()) throw error;
    return false;
  } finally {
    workspace.opening.delete(path);
  }
  // Hand ownership of the pending path to the normal tab open synchronously.
  return openTab();
}
