// A rename can replace an entire parent directory in one event.
export function affectsDocument(paths, changes) {
  return paths.some(path => {
    while (path) {
      if (changes.has(path)) return true;
      const end = path.lastIndexOf("/");
      if (end < 0) break;
      path = path.slice(0, end);
    }
    return false;
  });
}

// One outstanding read per document. Any newer event invalidates its result.
export function observeDocument({ read, dirty, blocked, apply, notice }) {
  let pending = false;
  let running;
  let disposed = false;

  async function drain() {
    try {
      while (pending && !disposed && !blocked()) {
        pending = false;
        let result;
        try {
          result = await read();
        } catch {
          result = { event: "unavailable" };
        }
        if (disposed || pending) continue;
        if (blocked()) {
          pending = true;
          break;
        }
        if (result.event === "changed" && !dirty()) {
          apply(result);
          notice(null);
        } else {
          notice(result.event === "unchanged" ? null : result.event);
        }
      }
    } finally {
      running = undefined;
    }
  }
  function resume() {
    if (pending && !disposed && !blocked()) running ??= drain();
    return running;
  }
  return {
    check() { pending = true; return resume(); },
    invalidate() { if (running) pending = true; },
    resume,
    dispose() { disposed = true; },
  };
}
