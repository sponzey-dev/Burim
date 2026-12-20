export function replacementEdit(text, matches, replacement) {
  const changed = matches.filter(({ start, end }) => text.slice(start, end) !== replacement);
  if (!changed.length) return;

  const start = changed[0].start;
  let end = start;
  const pieces = [];
  for (const match of changed) {
    pieces.push(text.slice(end, match.start), replacement);
    end = match.end;
  }
  return { start, end, text: pieces.join(""), count: changed.length };
}
