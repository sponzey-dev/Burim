export function renderExternalActivity({ badge, status, list, details, summary }, scan, folder, createRow = () => document.createElement("li")) {
  const count = folder?.running ?? 0;
  const rows = folder?.rows ?? [];
  switch (scan) {
    case "ready":
      badge.textContent = count ? `External CLIs · ${count} running` : "External CLIs · Recent activity";
      status.textContent = "";
      break;
    case "unavailable":
      badge.textContent = count ? `External CLIs · ${count} last seen` : "External CLIs · Scan unavailable";
      status.textContent = "Scan unavailable. Displaying last known activity.";
      break;
    default:
      badge.textContent = "External CLIs · Checking";
      status.textContent = "Checking external terminals…";
  }
  badge.hidden = scan === "ready" && !count && !rows.length;
  details.hidden = badge.hidden;
  summary.textContent = badge.textContent;
  if (details.hidden) {
    badge.textContent = "";
    details.open = false;
  }
  status.hidden = !status.textContent;
  list.replaceChildren(...rows.map(({ agent, pid, terminal, state }) => {
    const entry = createRow();
    entry.textContent = `${agent} · PID ${pid} · ${terminal} · ${state}`;
    return entry;
  }));
}
