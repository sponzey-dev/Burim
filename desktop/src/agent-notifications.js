import { agentEvents } from "./agent-state.js";
import { bindMessage, t } from "./i18n.js";

const settingsKey = "burim.agent-notifications";

function loadSettings() {
  try {
    const saved = JSON.parse(localStorage.getItem(settingsKey));
    return { blocked: saved?.blocked !== false, done: saved?.done !== false };
  } catch {
    return { blocked: true, done: true };
  }
}

export function createAgentNotifications(invoke, element, report) {
  const settings = loadSettings();
  const dialog = element("agent-notification-settings");
  const allow = element("notify-allow");
  const prefix = crypto.getRandomValues(new Uint32Array(4)).join("-");
  const checkbox = { blocked: element("notify-blocked"), done: element("notify-done") };
  let triedPermission = false;
  let currentPermission;
  let sequence = 0;
  let revision = 0;
  let badge;
  let active = new Map();

  function publish(waiting) {
    badge = waiting;
    const events = Array.from(active.values(), event => event.notification).filter(Boolean);
    const snapshot = { live: Array.from(active.keys()), events, waiting, revision: ++revision };
    void invoke("publish_agent_notifications", { snapshot }).catch(report);
  }

  function permission(request = false) {
    void invoke("agent_notification_permission", { request }).catch(report);
  }

  function showPermission(key) {
    currentPermission = key;
    bindMessage(element("notify-permission"), key);
    allow.hidden = key !== "notifications.permission_prompt";
  }

  function refreshSettings() {
    if (!currentPermission) showPermission("notifications.permission_loading");
    permission();
  }

  allow.onclick = () => permission(true);
  for (const [type, input] of Object.entries(checkbox)) {
    input.onchange = () => {
      const next = { ...settings, [type]: input.checked };
      const error = element("notify-save-error");
      try {
        localStorage.setItem(settingsKey, JSON.stringify(next));
      } catch {
        input.checked = settings[type];
        error.hidden = false;
        return;
      }
      Object.assign(settings, next);
      error.hidden = true;
      if (!input.checked) {
        for (const event of active.values()) {
          if (event.kind === type) delete event.notification;
        }
      }
      if (badge != null) publish(badge);
      if (input.checked) permission(true);
    };
  }

  return {
    permission: showPermission,
    focus() {
      if (currentPermission === "notifications.permission_prompt") triedPermission = false;
      if (dialog.open) refreshSettings();
    },
    settings() {
      for (const [type, input] of Object.entries(checkbox)) input.checked = settings[type];
      element("notify-save-error").hidden = true;
      dialog.showModal();
      refreshSettings();
    },
    get(id) {
      return active.get(id);
    },
    sync(agents, waiting, refreshBadge) {
      // Use the classified state, never the number of times the sidebar rendered.
      const oldByItem = new Map(Array.from(active.values(), event => [event.item, event]));
      const next = new Map();
      for (const { workspace, item } of agents) {
        for (const kind of agentEvents(item.agentStatus)) {
          const old = oldByItem.get(item);
          const { request, reason } = item.agentStatus;
          if (old?.agent === item.agent && old.kind === kind &&
              old.reason === reason && (old.request == null || old.request === request)) {
            // A visible prompt may precede the matching OSC packet.
            old.request ??= request;
            next.set(old.id, old);
            continue;
          }
          const id = `${prefix}-${++sequence}`;
          const event = { id, kind, request, reason, workspace, item, agent: item.agent };
          if (settings[kind]) {
            const parent = workspace.sidebarPath?.textContent;
            const name = parent?.startsWith("#") ? `${workspace.name} · ${parent}`
              : parent ? `${parent}/${workspace.name}` : workspace.name;
            event.notification = {
              id, kind,
              title: `${name} · ${item.agent.name} · ${item.name()}`,
              body: t(`notifications.${reason ?? kind}`),
            };
          }
          next.set(id, event);
        }
      }
      const changed = next.size !== active.size ||
        Array.from(next.keys()).some(id => !active.has(id));
      active = next;
      if (!triedPermission && agents.length && document.hasFocus() && (settings.blocked || settings.done)) {
        triedPermission = true;
        permission(true);
      }
      if (!changed && badge === waiting && !refreshBadge) return;
      publish(waiting);
    },
  };
}
