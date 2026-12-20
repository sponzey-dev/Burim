// A process can change conversations without changing its terminal or PID.
export function mergeSave(agent, observation) {
  const previous = agent.save?.id;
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
    : agent.pendingName || agent.savingName ? "name_pending" : null;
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

