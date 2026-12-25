// Only a live workspace may consume its results. Opening a nested workspace
// changes ownership even when the parent is still open.
export function discover(spaces, workspace, load) {
  const scope = [...spaces.values()];
  const matches = scan => scan?.scope.length === spaces.size &&
    scan.scope.every(item => spaces.get(item.id) === item);
  if (matches(workspace.scanning)) return workspace.scanning.promise;
  const scan = { scope };
  workspace.scanning = scan;
  scan.promise = load().then(result => {
    if (workspace.scanning !== scan || spaces.get(workspace.id) !== workspace ||
        !matches(scan)) return null;
    return result;
  }).finally(() => {
    if (workspace.scanning === scan) delete workspace.scanning;
  });
  return scan.promise;
}

export function additions(rows, candidates) {
  const key = entry => entry.agent + ":" + entry.id;
  const seen = new Set(rows.map(row => key(row.entry)));
  return candidates.filter(entry => {
    if (seen.has(key(entry))) return false;
    seen.add(key(entry));
    return true;
  });
}

export function uniqueCandidate({ entries, partial }) {
  const [entry] = entries;
  return !partial && entries.length === 1 && entry.agent === "codex" &&
    typeof entry.source === "string" ? entry : null;
}

export function visibleForAssignment(entry) {
  return !entry.source || typeof entry.source === "string";
}
