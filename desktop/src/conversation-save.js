export function checkingLink(agent) {
  return agent?.name === "Codex" && ["checking", "last"].includes(agent.save?.state);
}

export function changedCodexChat(agent, next) {
  if (agent.name !== "Codex" || agent.save?.revision === next.save?.revision) return false;
  const revision = checkingLink(agent) ? agent.save.previousRevision : agent.save?.revision;
  return Boolean(agent.save?.id || checkingLink(agent)) && next.save?.previousRevision !== revision;
}

export function agentTitle(agent, t) {
  if (checkingLink(agent)) {
    // Keep the qualifier visible even in a narrow tab.
    return [t("agent_menu.save_" + agent.save.state), agent.lastDisplay?.name].filter(Boolean).join(" · ");
  }
  return agent?.pendingName ?? agent?.conversation?.name ?? agent?.conversation?.legacyName;
}

// A process can change conversations without changing its terminal or PID.
export function mergeSave(agent, observation) {
  const previous = agent.save?.id;
  const from = observation.save?.previousRevision;
  const interrupted = agent.name === "Codex" && from != null && from === agent.save?.revision;
  if (interrupted && previous) {
    const chat = agent.conversation;
    if (chat?.id === previous) {
      agent.lastDisplay = { revision: from, name: chat.name ?? chat.legacyName };
    }
    const draft = agent.confirmName ?? agent.failedName;
    const value = agent.pendingName ?? draft?.value;
    const target = agent.pendingTarget ?? draft?.id ?? chat?.id;
    if (target === previous && value != null) agent.heldName = { id: previous, value };
  }
  if (!checkingLink(observation) || agent.lastDisplay?.revision !== from) delete agent.lastDisplay;
  if (previous && (previous !== observation.save?.id || agent.save.revision !== observation.save?.revision)) {
    delete agent.pendingName;
    delete agent.failedName;
    delete agent.confirmName;
    delete agent.pendingTarget;
    delete agent.pendingBlank;
    delete agent.identified;
  }
  if (agent.save?.retry !== observation.save?.retry ||
      agent.save?.failedAt !== observation.save?.failedAt) delete agent.retryError;
  agent.save = observation.save;
  agent.conversation = observation.conversation;
  // Never re-submit an interrupted write. Only offer a new confirmation on
  // a verified return to its original conversation in this same process.
  const held = agent.heldName;
  if (held && agent.save?.state === "saved" && agent.save.id === held.id &&
      agent.conversation?.id === held.id) {
    delete agent.heldName;
    const current = agent.conversation.name ?? "";
    if (current !== held.value) agent.confirmName = { ...held, previous: current };
  }
}

export function draftAction(agent) {
  if (agent.name !== "Codex") return "check-age";
  if (agent.pendingName && agent.pendingName === agent.conversation?.name) return "unchanged";
  if (agent.save.manual || agent.save.recovered) return "confirm";
  if (agent.pendingTarget) return agent.pendingTarget === agent.save.id ? "apply" : "confirm";
  // A clear or another report between the blank prompt and the first
  // confirmed ID makes even a recently created conversation ambiguous.
  return agent.pendingBlank != null && agent.save.revision === agent.pendingBlank + 1
    ? "check-age" : "confirm";
}

export function saveView(agent, observed) {
  const save = observed ? agent.save : null;
  const state = agent.retryError?.missing ? "unknown"
    : save?.state === "saved" && save.manual ? "manual" : save?.state ?? "unknown";
  const retry = state === "failed" && save.retry;
  const name = agent.confirmName ? "name_confirm"
    : agent.failedName && agent.failedName.id === agent.save?.id ? "name_failed"
    : agent.pendingName || agent.savingName ? "name_pending"
    : agent.heldName && checkingLink(agent) ? "name_held" : null;
  return { state, name, action: retry ? "retry" : ["failed", "unknown"].includes(state) ? "find" : null };
}

export function risks(agent, observed) {
  const { state, name } = saveView(agent, observed);
  const key = [agent.terminalId, agent.pid, agent.started, agent.save?.id, agent.save?.revision];
  const result = [];
  if (state !== "saved" && state !== "manual" && !(state === "pending" && agent.save.empty)) {
    result.push({ key: JSON.stringify([...key, state, agent.save?.failedAt]), reason: "save_" + state });
  }
  if (name) result.push({ key: JSON.stringify([...key, name]), reason: name });
  if (agent.heldName && name !== "name_held") {
    result.push({ key: JSON.stringify([...key, "name_held", agent.heldName.id]), reason: "name_held" });
  }
  return result;
}

export function needsConfirmation(before, after) {
  const accepted = new Set(before.map(r => r.key));
  return after.some(r => !accepted.has(r.key));
}

// Share in-flight work for a foreground process outside the regular activity poll.
// Saving a name is also an explicit retry if the history read finished late.
export function recoverCodex(agent, probe, retry = false) {
  const save = agent?.save;
  if (agent?.name !== "Codex" || !save?.canAssign || save.id || save.state !== "unknown") return;
  if (agent.probe?.revision === save.revision && (!retry || agent.probe.running)) return agent.probe.result;
  const attempt = { revision: save.revision, running: true };
  agent.probe = attempt;
  attempt.result = probe({
    terminal: agent.terminalId, pid: agent.pid, started: agent.started, revision: save.revision,
  }).finally(() => { attempt.running = false; });
  return attempt.result;
}

