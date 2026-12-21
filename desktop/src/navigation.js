// A pending directory read may outlive its workspace, selection or a manual collapse.
export async function navigateTree(folder, path, current, ready, expand) {
  let prefix = "";
  for (const name of path.split("/")) {
    if (!current() || !await ready(folder) || !current() || folder.disposed) return;
    prefix = prefix ? prefix + "/" + name : name;
    const entry = folder.children.get(prefix);
    if (!entry) return;
    if (entry.folder) expand(prefix,entry);
    if (prefix === path) return entry;
    if (!entry.folder) return;
    folder = entry.folder;
  }
}

export class Locations {
  entries = [];
  index = -1;
  visit(path, offset, reason = "jump") {
    if (this.replaying) return;
    const last = this.entries[this.index];
    if (last?.path === path && reason === "open" && last.offset === offset) return;
    if (last?.path === path && (this.opened || reason === "cursor" ||
        (reason === "edit" && this.typing) || last.offset === offset)) {
      if (reason === "edit") this.entries.splice(this.index + 1);
      last.offset = offset;
    } else {
      this.entries.splice(++this.index, Infinity, { path, offset });
      if (this.entries.length > 200) {
        this.entries.shift();
        this.index--;
      }
    }
    this.opened = reason === "open";
    this.typing = reason === "edit";
  }
  step(delta) {
    this.opened = this.typing = false;
    const entry = this.entries[this.index + delta];
    if (entry) this.index += delta;
    return entry;
  }
  relocate(from, to) {
    for (let i = this.entries.length - 1; i >= 0; i--) {
      const entry = this.entries[i];
      if (entry.path !== from && !entry.path.startsWith(from + "/")) continue;
      if (to) entry.path = to + entry.path.slice(from.length);
      else {
        this.entries.splice(i, 1);
        if (i <= this.index) this.index--;
      }
    }
  }
}

// Unlike edit locations this contains no cursor positions or draft contents.
// Each workspace owns one history, discarded with the workspace.
export class ClosedFiles {
  #paths = [];
  #opening = false;

  get available() { return !this.#opening && this.#paths.length > 0; }

  record(item) {
    if (item.kind !== "editor" && item.kind !== "viewer") return;
    this.#paths = this.#paths.filter(path => path !== item.path);
    this.#paths.push(item.path);
  }

  relocate(from, to) {
    const paths = new Set();
    for (let path of this.#paths) {
      if (path === from || path.startsWith(from + "/")) {
        if (!to) continue;
        path = to + path.slice(from.length);
      }
      paths.delete(path);
      paths.add(path);
    }
    this.#paths = [...paths];
  }

  async reopen(open) {
    if (!this.available) return;
    this.#opening = true;
    const path = this.#paths.at(-1);
    try {
      // Success or a reported file error consumes this entry. Losing the
      // destination during the read leaves it available for the next attempt.
      if (await open(path)) this.#paths = this.#paths.filter(p => p !== path);
    } finally {
      this.#opening = false;
    }
  }
}
