// Entries are ordered by observation batch, not by the order of writes within it.
// A true value means that the path was gone when the batch was checked.
export class RecentFiles {
  constructor(limit = 100) {
    this.limit = limit;
    this.entries = new Map();
    this.gap = false;
    this.unavailable = false;
  }

  add(changes) {
    for (const [path, deleted] of Object.entries(changes)) {
      if (path.split("/").some(part => !part || part === "." || part === ".." || part === ".git")) continue;
      this.entries.delete(path);
      this.entries.set(path, deleted);
      if (this.entries.size > this.limit) this.entries.delete(this.entries.keys().next().value);
    }
  }
}

export function routeFileEvent(workspaces, event) {
  const workspace = workspaces.get(event.id);
  if (!workspace || workspace.watchRevision !== event.revision) return;
  if (event.rescan || event.reset) workspace.recent.gap = true;
  if (event.recent) workspace.recent.add(event.recent);
  return workspace;
}
