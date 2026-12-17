export function createCodexStatus() {
  const records = new Map();
  const states = {
    working: { state: "working" },
    blocked: { state: "blocked" },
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
      if (id && !["startup/trust", "startup/hooks", "startup/update"].includes(id)) return;
      if (state === "clear" && (!app || app === "codex")) records.delete(id);
      else if (app === "codex" && Object.hasOwn(states, state)) records.set(id, states[state]);
    },
    current() {
      for (const [id, observation] of records) {
        if (id && observation.state === "blocked") return observation;
      }
      return records.get("");
    },
    reset() { records.clear(); },
  };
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
  if (/^[›❯]\s*\d+[.)]/.test(screen[index]) &&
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

export function advanceAgentState(previous, { state, completed, interrupted }, seen) {
  const finished = state === "idle" && completed && previous?.working;
  const stillUnread = (state === "idle" || state === "unknown") && previous?.unread;
  const unread = !seen && Boolean(finished || stillUnread);
  // A CLI can repaint its ready prompt in a different PTY write from the completion marker.
  const working = state === "working" || ((state === "idle" || state === "unknown") &&
    !finished && !interrupted && Boolean(previous?.working));
  const blocked = state === "blocked" || (state === "unknown" && Boolean(previous?.blocked));
  return { state: state === "idle" && unread ? "done" : state, working, unread, blocked };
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
  if (item.agent.name === "Codex") {
    const status = item.codexStatus?.current();
    if (status) return status;
  }
  const { buffer, rows } = item.terminal;
  const lines = [];
  for (let i = 0; i < rows; i++) {
    lines.push(buffer.active.getLine(buffer.active.baseY + i)?.translateToString(true) ?? "");
  }
  return inspectScreen(item.agent.name, lines);
}
