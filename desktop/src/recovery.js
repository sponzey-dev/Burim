// One writer per editor. Only take a snapshot when the write can start.
// A failed write stays pending until the next edit, blur or explicit flush.
export function checkpoints({ composing, read, write, warn }) {
  let timer, deadline, running, pending = false, disposed = false;

  function stopTimers() {
    clearTimeout(timer);
    clearTimeout(deadline);
    timer = deadline = undefined;
  }

  async function flush(clear = false) {
    stopTimers();
    while (running) await running;
    if (clear === true) pending = true;
    if (disposed || composing() || !pending) return;
    pending = false;
    running = (async () => {
      try {
        await write(clear === true ? null : read());
        warn(false);
      } catch {
        pending = true;
        warn(true);
      }
    })().finally(() => { running = undefined; });
    await running;
  }

  function change(cursorOnly = false) {
    if (disposed) return;
    pending = true;
    if (composing()) return;
    if (cursorOnly && timer) return;
    clearTimeout(timer);
    timer = setTimeout(flush, cursorOnly ? 1200 : 500);
    deadline ??= setTimeout(flush, 3000);
  }

  return {
    change, flush: () => flush(), clear: () => flush(true),
    dispose() { disposed = true; stopTimers(); },
  };
}

export function destination(entry, root, item) {
  if (entry.root !== root || item?.kind !== "editor" || item.path !== entry.path) return "unavailable";
  const current = item.draft();
  if (current.target !== entry.draft.target) return "unavailable";
  if (!item.dirty()) return "restore";
  return entry.draft.base === current.base && entry.draft.text === current.text ? "duplicate" : "occupied";
}
