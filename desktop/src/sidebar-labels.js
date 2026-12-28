const graphemes = new Intl.Segmenter(undefined, { granularity: "grapheme" });
const split = text => Array.from(graphemes.segment(text), part => part.segment);

export function agentLabels(rows) {
  const counts = new Map();
  for (const { name } of rows) counts.set(name, (counts.get(name) ?? 0) + 1);
  return rows.map(({ name, number }) => counts.get(name) > 1 ? name + " #" + number : name);
}

// The cut point belongs to the label, not a fixed character count. Keep the
// first differing grapheme even when the names also share a long ending.
export function compactLabel(name, peers, fits) {
  if (fits(name)) return name;
  if (!fits("…")) return "";
  const parts = split(name);
  let start = 0;
  for (const peer of peers) {
    if (name === peer) continue;
    const other = split(peer);
    let i = 0;
    while (i < parts.length && parts[i] === other[i]) i++;
    start = Math.max(start, i);
  }

  function longest(limit, render) {
    let lo = 0, hi = limit;
    while (lo < hi) {
      const mid = Math.ceil((lo + hi) / 2);
      if (fits(render(mid))) lo = mid;
      else hi = mid - 1;
    }
    return render(lo);
  }

  if (start && start < parts.length) {
    const tail = parts.slice(start).join("");
    if (fits("…" + tail)) {
      if (peers.some(peer => peer !== name && peer.endsWith(tail))) {
        return longest(start, n => parts.slice(0, n).join("").trimEnd() + "…" + tail);
      }
      // Keep whole preceding words, e.g. the conversation name before #2.
      let result = "…" + tail;
      for (let i = start - 1; i > 0; i--) {
        if (!/\s/.test(parts[i - 1])) continue;
        const longer = "…" + parts.slice(i).join("");
        if (!fits(longer)) break;
        result = longer;
      }
      return result;
    }
    const middle = longest(parts.length - start, n =>
      n ? "…" + parts.slice(start, start + n).join("").trimEnd() + "…" : "…");
    if (middle !== "…") return middle;
    if (fits("…" + parts[start])) return "…" + parts[start];
  }
  return longest(parts.length, n => parts.slice(0, n).join("").trimEnd() + "…");
}

// Keep each group's original labels separate from the rendered text. Observing
// the label slot also catches space taken by status counts and review buttons.
export function sidebarLabels() {
  const context = document.createElement("canvas").getContext("2d");
  const labels = new Map();
  function fit(span) {
    const entry = labels.get(span);
    if (!entry || !span.isConnected) return;
    const width = span.getBoundingClientRect().width;
    if (!width) return;
    const style = getComputedStyle(span);
    context.font = style.fontWeight + " " + style.fontSize + " " + style.fontFamily;
    const text = compactLabel(entry.name, entry.peers, value => context.measureText(value).width <= width);
    if (span.textContent !== text) span.textContent = text;
  }
  const observer = new ResizeObserver(entries => {
    for (const {target} of entries) fit(target);
  });
  function update(rows, names) {
    const peers = names ?? rows.map(row => row.name);
    rows.forEach(({span}, i) => {
      const name = peers[i];
      const old = labels.get(span);
      if (old && old.name === name && old.peers.length === peers.length &&
          old.peers.every((p, j) => p === peers[j])) return;
      labels.set(span, {name, peers});
      span.dataset.full = name;
      refresh(span);
    });
  }
  function remove(span) {
    observer.unobserve(span);
    labels.delete(span);
  }
  function refresh(span) {
    if (!labels.has(span)) return;
    observer.unobserve(span);
    observer.observe(span);
  }
  return { update, remove, refresh };
}
