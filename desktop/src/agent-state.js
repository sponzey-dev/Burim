const startupRequests = new Set(["startup/trust", "startup/hooks", "startup/update"]);

export function createCodexStatus(onTask = () => {}) {
  let working = false;
  function finish(reason) {
    if (working) onTask(reason);
    working = false;
  }
  const records = new Map();
  let sequence = 0;
  let awaitingRepaint = false;
  function endRequest(id) {
    if (records.get(id)?.state === "blocked") awaitingRepaint = true;
    records.delete(id);
  }
  const states = {
    working: { state: "working" },
    done: { state: "idle", completed: true },
    idle: { state: "idle", interrupted: true },
    error: { state: "idle", interrupted: true },
  };
  return {
    update(payload) {
      if (payload.length > 2048) return;
      const fields = new Map();
      for (const part of payload.split(":")) {
        const index = part.indexOf("=");
        const key = part.slice(0, index);
        if (index < 1 || fields.has(key)) return;
        fields.set(key, part.slice(index + 1));
      }
      const id = fields.get("id") ?? "";
      const app = fields.get("app");
      const state = fields.get("state");
      if (state === "clear" && (!app || app === "codex")) {
        if (id) endRequest(id);
        else for (const key of records.keys()) endRequest(key);
        return;
      }
      if (app !== "codex") return;
      if (state === "blocked") {
        const kind = fields.get("kind");
        const reason = kind === "question" ? "question"
          : kind === "permission" || kind === "approval" ? "approval" : undefined;
        // Only track named input requests, never unrelated progress records.
        if (id && !startupRequests.has(id) &&
            (!reason || !/^[a-zA-Z0-9][a-zA-Z0-9._/-]{0,127}$/.test(id))) return;
        const old = records.get(id);
        if (old?.state === "blocked" && old.reason === reason) return;
        if (id && !old && records.size >= 32) return;
        records.set(id, { state, reason, request: ++sequence });
      } else if (Object.hasOwn(states, state)) {
        if (id) {
          endRequest(id);
          return;
        }
        if (state === "working") {
          if (!working) onTask("start");
          working = true;
        } else finish(state === "done" ? "done" : "interrupted");
        if (state !== "working") {
          for (const key of records.keys()) endRequest(key);
        } else endRequest("");
        records.set("", states[state]);
      }
    },
    current() {
      for (const [id, observation] of records) {
        if (id && observation.state === "blocked") return observation;
      }
      return records.get("");
    },
    // A resolution packet can precede the redraw that removes the old
    // question. A new explicit blocked packet always takes precedence.
    fromScreen(screen, status) {
      if (awaitingRepaint) {
        if (screen.state !== "blocked") awaitingRepaint = false;
        if (screen.state === "blocked" || screen.state === "unknown") {
          return status || { state: "unknown", resolved: true };
        }
      }
      return status && screen.state !== "blocked" ? status : screen;
    },
    reset() { finish("interrupted"); records.clear(); awaitingRepaint = false; },
  };
}

function codexRequest(screen, index, footer) {
  const before = screen.slice(0, index);
  const options = /^›\s*\d+[.)]/.test(screen[index]);
  if (/enter to submit answer/i.test(footer) &&
      /(?:esc to (?:interrupt|clear notes)|tab to add notes)/i.test(footer) &&
      before.some(line => /^Question \d+\/\d+\b/i.test(line))) {
    return { state: "blocked", reason: "question" };
  }
  if (options && /enter to confirm or esc to cancel/i.test(footer) &&
      (/^›\s*1[.)]\s*Yes, proceed\b/i.test(screen[index]) ||
       before.some(line => /^Would you like to run the following command\?/i.test(line)))) {
    return { state: "blocked", reason: "approval" };
  }
}

// Inspect the live screen, never the user's scrollback or stored conversation.
export function inspectScreen(agent, lines) {
  const codex = agent === "Codex";
  const unknown = { state: "unknown" };
  if (!codex && agent !== "Claude Code") return unknown;
  const screen = lines.map(s => s.trim()).filter(Boolean);
  const cursor = codex ? /^›(?:\s|$)/ : /^❯(?:\s|$)/;
  const index = screen.findLastIndex(line => cursor.test(line));
  if (index === -1) return unknown;
  const footer = screen.slice(index + 1).join(" ");
  if (codex) {
    const request = codexRequest(screen, index, footer);
    if (request) return request;
  } else if (/^[›❯]\s*\d+[.)]/.test(screen[index]) &&
      /(?:esc to cancel|enter to confirm|enter to select)/i.test(footer)) return { state: "blocked" };
  if (index < screen.length - 5) return unknown;
  const preceding = screen.slice(Math.max(0, index - 6), index);
  if (codex) {
    if (/[•◦]\s.*esc to interrupt/i.test(preceding.slice(-3).join(" "))) return { state: "working" };
    if (!/\? for shortcuts|^gpt-\S+ .*·/i.test(footer)) return unknown;
  } else {
    if (!/^─{3}/.test(screen[index + 1] ?? "")) return unknown;
    if (/esc to interrupt/i.test(footer)) return { state: "working" };
    if (!/^─{3}/.test(screen[index - 1] ?? "")) return unknown;
  }

  // A previous turn's completion can still be visible after the next prompt or a canceled request.
  const turn = preceding.slice(preceding.findLastIndex(line => cursor.test(line)) + 1);
  const marker = codex
    ? /^Worked for \d[\dhms. ]* • \d{1,2}:\d{2}$/
    : /^[✻✽✶✢]\s+\S+ for \d[\dhms. ]* · done \d{1,2}:\d{2}(?: [AP]M)?$/;
  const ended = turn.findLastIndex(line => marker.test(line));
  const interrupted = turn.slice(ended + 1).some(line =>
    /^(?:■ Conversation interrupted|✗ You canceled|⎿\s+Rejected|!?\s*Interrupted ·)/.test(line));
  return { state: "idle", completed: ended !== -1 && !interrupted, interrupted };
}

export function advanceAgentState(previous, { state, completed, interrupted, reason, request, resolved }, seen) {
  const finished = state === "idle" && completed && previous?.working;
  const stillUnread = (state === "idle" || state === "unknown") && previous?.unread;
  const unread = !seen && Boolean(finished || stillUnread);
  // A CLI can repaint its ready prompt in a different PTY write from the completion marker.
  const working = state === "working" || ((state === "idle" || state === "unknown") &&
    !finished && !interrupted && Boolean(previous?.working));
  const blocked = state === "blocked" || (state === "unknown" && !resolved && Boolean(previous?.blocked));
  const next = { state: state === "idle" && unread ? "done" : state, working, unread, blocked };
  if (blocked) {
    next.reason = state === "unknown" ? previous.reason : reason;
    next.request = state === "unknown" ? previous.request : request;
  }
  return next;
}

export function isCurrentAgent(item) {
  return item?.agent && item.running() && item.agent.terminalId === item.terminalId();
}

export function agentBuckets(items) {
  const groups = { working: [], blocked: [], done: [] };
  for (const item of items) {
    if (!isCurrentAgent(item)) continue;
    const status = item.agentStatus;
    if (status?.state === "blocked") groups.blocked.push(item);
    else if (status?.state === "working") groups.working.push(item);
    else if (status?.unread) groups.done.push(item);
  }
  return groups;
}

// Keep the original target even if a row is removed or a terminal is reused.
export function agentChoice(item, kind) {
  const { agent, agentStatus: {reason, request} } = item;
  const chat = agent.conversation?.id;
  return items => items.includes(item) && item.agent === agent && agent.conversation?.id === chat &&
    item.agentStatus?.request === request && item.agentStatus?.reason === reason &&
    agentBuckets([item])[kind].length === 1;
}

// Sidebar clicks and shortcut modifiers can precede a cancelled navigation.
export function agentInteraction(item, event) {
  if (!item?.panel?.contains(event.target)) return false;
  if (event.type === "pointerdown") return true;
  return !event.metaKey && !event.ctrlKey && !event.altKey &&
    !["Control", "Shift", "Alt", "Meta", "Tab"].includes(event.key);
}

export function agentGroupView(rows, external, waiting, folded, filter) {
  const present = filter ? waiting > 0 : Boolean(rows || external);
  return { present, visible: present && (filter || !folded), toggle: present && !filter };
}

export function agentEvents(status) {
  if (status?.blocked) return ["blocked"];
  if (status?.unread) return ["done"];
  return [];
}

export function nextWaitingAgent(items, current) {
  const waiting = items.filter(item => item.agentStatus?.state === "blocked");
  return waiting[(waiting.indexOf(current) + 1) % waiting.length];
}

export function terminalState(item) {
  if (!item.agent || !item.running()) return { state: "unknown" };
  const codex = item.agent.name === "Codex" ? item.codexStatus : null;
  const status = codex?.current();
  if (status && (status.state !== "working" || !item.terminal)) return status;
  const { buffer, rows } = item.terminal;
  const lines = [];
  // In the ordinary working state only inspect the footer. A live input
  // panel must have a submit or confirm hint before scanning the rest.
  for (let i = rows - 1; i >= 0; i--) {
    const line = buffer.active.getLine(buffer.active.baseY + i)?.translateToString(true) ?? "";
    if (line.trim()) lines.push(line);
    if (status && lines.length === 3 && !/submit answer|esc to cancel/i.test(lines.join(" "))) {
      return codex.fromScreen(status, status);
    }
  }
  const screen = inspectScreen(item.agent.name, lines.reverse());
  return codex ? codex.fromScreen(screen, status) : screen;
}
