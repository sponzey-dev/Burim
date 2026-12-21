// Keep the terminator with its line. A missing final newline is an edit.
export function lines(text) {
  return text.match(/[^\n]*\n|[^\n]+$/g) ?? [];
}

// Bound both the comparison matrix and the number of rows rendered in WebKit.
// Strip shared edges first, so a small edit in a long file stays cheap.
function edits(base, side, key) {
  let start = 0, end = base.length, last = side.length;
  while (start < end && base[start] === side[start]) start++;
  while (end > start && last > start && base[end-1] === side[last-1]) { end--; last--; }
  const stride = last - start + 1;
  const cells = (end - start + 1) * stride;
  if (cells > 4_000_000) return null;
  const lengths = new Uint16Array(cells);
  const at = (i, j) => (i - start) * stride + j - start;
  for (let i = end - 1; i >= start; i--) {
    for (let j = last - 1; j >= start; j--) {
      const k = at(i, j);
      lengths[k] = base[i] === side[j] ? 1 + lengths[k+stride+1]
        : Math.max(lengths[k+stride], lengths[k+1]);
    }
  }

  const result = [];
  let i = start, j = start;
  while (i < end || j < last) {
    if (i < end && j < last && base[i] === side[j]) { i++; j++; continue; }
    const from = i, before = j;
    while (i < end || j < last) {
      if (i < end && j < last && base[i] === side[j]) break;
      if (j === last || (i < end && lengths[at(i+1,j)] >= lengths[at(i,j+1)])) i++;
      else j++;
    }
    // Deleting one of several identical lines has multiple valid positions.
    // Include the interchangeable context so another edit there needs review.
    let lo = from, hi = i;
    if (j === before) {
      while (lo > (result.at(-1)?.to ?? 0) && base[lo-1] === base[i-(from-lo)-1]) lo--;
      while (hi < base.length && base[hi] === base[from+(hi-i)] && side[j+hi-i] === base[hi]) hi++;
    }
    result.push({ key, from: lo, to: hi, replacement: side.slice(before-(from-lo), j+hi-i) });
    j += hi-i;
    i = hi;
  }
  return result;
}

function project(base, from, to, changes, key) {
  const output = [];
  let pos = from;
  for (const change of changes) {
    if (change.key !== key) continue;
    output.push(...base.slice(pos, change.from), ...change.replacement);
    pos = change.to;
  }
  return output.concat(base.slice(pos, to));
}

// Each group covers a half-open range of the common original. Overlapping
// edits are grouped transitively, including insertions at the same position.
export function compare(original, text, rawDisk) {
  if (original == null || [original, text, rawDisk].some(s => s.length > 2_000_000)) return null;
  const base = lines(original), mine = lines(text), disk = lines(rawDisk.replaceAll("\r\n", "\n"));
  if (Math.max(base.length, mine.length, disk.length) > 10000) return null;
  const a = edits(base, mine, "mine"), b = edits(base, disk, "disk");
  if (!a || !b) return null;
  const all = a.concat(b).sort((x, y) => x.from - y.from || x.to - y.to);
  const parts = [];
  let pos = 0, left = 1, right = 1;
  function emit(to, group) {
    const before = base.slice(pos, to).join("");
    const l = project(base, pos, to, group, "mine");
    const r = project(base, pos, to, group, "disk");
    parts.push({ before, mine: l.join(""), disk: r.join(""), left, right, changed: group.length > 0 });
    left += l.length;
    right += r.length;
    pos = to;
  }
  for (let i = 0; i < all.length;) {
    const first = all[i++];
    if (first.from > pos) emit(first.from, []);
    const group = [first];
    let end = first.to;
    while (i < all.length) {
      const next = all[i];
      const joinsLastLine = next.from === end && end === base.length &&
        group.some(c => c.replacement.length && !c.replacement.at(-1).endsWith("\n"));
      if (next.from >= end && next.from !== first.from && !joinsLastLine) break;
      group.push(next);
      end = Math.max(end, next.to);
      i++;
    }
    emit(end, group);
  }
  if (pos < base.length) emit(base.length, []);
  return parts;
}

export function createReview(original, text, rawDisk) {
  const parts = compare(original, text, rawDisk);
  if (!parts) return null;
  for (const part of parts) {
    if (part.mine === part.disk || part.disk === part.before) part.value = part.mine;
    else if (part.mine === part.before) part.value = part.disk;
    else part.conflict = true;
  }
  const remaining = () => parts.filter(p => p.value === undefined).length;
  return {
    parts, remaining,
    resolve(part, choice, input) {
      if (!part.conflict) return;
      part.choice = choice;
      if (choice === "manual") {
        part.manual = input;
        // A replacement in the middle must not swallow the next line.
        part.value = input && !input.endsWith("\n") && part !== parts.at(-1)
          ? input + "\n" : input;
      } else {
        part.value = part[choice];
      }
    },
    result: () => remaining() ? null : parts.map(p => p.value).join(""),
  };
}
