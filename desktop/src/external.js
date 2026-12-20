import { t } from "./i18n.js";

export function renderExternalActivity(panel, scan, folder, createRow = () => document.createElement("li")) {
  const { badge, status, list, details, summary } = panel;
  const hadRows = panel.folder?.rows?.length;
  panel.scan = scan;
  panel.folder = folder;
  const count = folder?.running ?? 0;
  const rows = folder?.rows ?? [];
  switch (scan) {
    case "ready":
      badge.textContent = t(count ? "external.running" : "external.recent", { count });
      status.textContent = "";
      break;
    case "unavailable":
      badge.textContent = t(count ? "external.last_seen" : "external.unavailable", { count });
      status.textContent = t("external.last_known");
      break;
    default:
      badge.textContent = t("external.checking");
      status.textContent = t("external.checking_terminals");
  }
  badge.hidden = scan === "ready" && !count && !rows.length;
  details.hidden = badge.hidden;
  summary.textContent = badge.textContent;
  if (details.hidden) {
    badge.textContent = "";
    details.open = false;
  } else if (!hadRows && rows.length) {
    details.open = true;
  }
  status.hidden = !status.textContent;
  list.replaceChildren(...rows.map(({ agent, pid, terminal, state }) => {
    const entry = createRow();
    const key = { running: "external.state_running", ended: "external.state_ended", "last seen": "external.state_last_seen" }[state];
    entry.textContent = t("external.process", { agent, pid, terminal, state: key ? t(key) : state });
    if (state === "running") entry.title = t("agent_menu.name_external");
    return entry;
  }));
}
