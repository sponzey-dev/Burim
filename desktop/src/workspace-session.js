export function captureWorkspaces(workspaces, selected, kept = new Set(), recovered = []) {
  return {
    version: 1,
    selected: selected?.path ?? null,
    recovered,
    workspaces: Array.from(workspaces, workspace => {
      const items = workspace.items.filter(item => item.kind === "terminal" || item.kind === "editor");
      const index = items.indexOf(workspace.active);
      return {
        path: workspace.path,
        active: index < 0 ? null : index,
        tabs: items.map(item => item.kind === "terminal"
          ? {
              kind: "terminal", number: item.number,
              ...(item.terminalId && { terminal: item.terminalId() }),
              ...(item.customName && { name: item.customName }),
            }
          : { kind: "editor", path: item.path, ...(kept.has(item) && { draft: item.draft() }) }),
      };
    }),
  };
}

export async function restoreWorkspaces(session, openFolder, openTab, activate, failed) {
  const seen = new Set();
  const restored = new Map();
  for (const entry of session.workspaces) {
    if (seen.has(entry.path)) continue;
    seen.add(entry.path);
    let workspace;
    try {
      workspace = await openFolder(entry.path);
    } catch (error) {
      failed(entry.path, error, entry.tabs.filter(tab => tab.draft).map(tab => ({
        path: `${entry.path}/${tab.path}`, draft: tab.draft,
      })));
      continue;
    }
    restored.set(entry.path, workspace);
    const items = [];
    for (const tab of entry.tabs) {
      try {
        items.push(await openTab(workspace, tab));
      } catch (error) {
        const path = `${entry.path}/${tab.path}`;
        failed(path, error, tab.draft ? [{ path, draft: tab.draft }] : []);
        items.push(undefined);
      }
    }
    activate(workspace, items[entry.active] ?? items.find(Boolean));
  }
  return restored.get(session.selected) ?? restored.values().next().value;
}
