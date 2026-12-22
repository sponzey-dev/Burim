const graphemes = new Intl.Segmenter(undefined, {granularity:"grapheme"});

// Maximum-weight ordered matches, first for characters, then for whole lines.
function matches(a, b, score) {
  const width = b.length + 1;
  const best = new Float64Array((a.length + 1) * width);
  for (let i = 0; i < a.length; i++) {
    for (let j = 0; j < b.length; j++) {
      const at = i * width + j;
      best[at + width + 1] = Math.max(best[at + width], best[at + 1], best[at] + score(i,j));
    }
  }
  const pairs = [];
  let i = a.length, j = b.length;
  while (i && j) {
    const at = i * width + j;
    if (best[at] === best[at - width]) i--;
    else if (best[at] === best[at - 1]) j--;
    else pairs.push([--i, --j]);
  }
  return pairs.reverse();
}

function ranges(chars, pairs, side) {
  const result = [];
  let start = 0;
  for (const pair of pairs) {
    const {index,segment} = chars[pair[side]];
    if (start < index) result.push([start,index]);
    start = index + segment.length;
  }
  const end = chars.at(-1)?.input.length ?? 0;
  if (start < end) result.push([start,end]);
  return result;
}

// Charge the whole render for candidate pairs. Very large replacements retain
// the existing row-level comparison and never allocate a quadratic table.
export function inlineChanges({before,after}, budget = {remaining:2_000_000}) {
  const result = new Map();
  if (!before.length || !after.length || before.length * after.length > 512) return result;
  const units = lines => lines.reduce((n,line) => n + line.text.length + 1, 0);
  const cost = units(before) * units(after);
  if (cost > 200_000 || cost > budget.remaining ||
      [...before,...after].some(line => line.text.length > 2000)) return result;
  budget.remaining -= cost;
  const split = line => Array.from(graphemes.segment(line.text));
  const left = before.map(split), right = after.map(split);
  const candidates = left.map(a => right.map(b => {
    const common = matches(a,b,(i,j) => Number(a[i].segment === b[j].segment));
    const similarity = 2 * common.length / (a.length + b.length || 1);
    if (similarity < 0.5 || !common.some(([i]) => a[i].segment.trim())) return;
    return {similarity,common};
  }));
  const aligned = matches(left,right,(i,j) => candidates[i][j]?.similarity ?? 0);
  if (!aligned.length && before.length + after.length > 2) return result;
  let i = 0, j = 0, row = 0;
  function unpaired(endI,endJ) {
    while (i < endI || j < endJ) {
      if (i < endI) result.set(before[i++], {row,ranges:[]});
      if (j < endJ) result.set(after[j++], {row,ranges:[]});
      row++;
    }
  }
  for (const [x,y] of aligned) {
    unpaired(x,y);
    const {common} = candidates[x][y];
    result.set(before[i], {row,ranges:ranges(left[i],common,0)});
    result.set(after[j], {row,ranges:ranges(right[j],common,1)});
    i++; j++; row++;
  }
  unpaired(before.length,after.length);
  return result;
}
