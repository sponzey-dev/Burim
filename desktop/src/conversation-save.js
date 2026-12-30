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
  const changed = previous && (previous !== observation.save?.id || agent.save.revision !== observation.save?.revision);
  if (interrupted && previous) {
    const chat = agent.conversation;
    if (chat?.id === previous) {
      agent.lastDisplay = { revision: from, name: chat.name ?? chat.legacyName };
    }
  }
  if (!checkingLink(observation) || agent.lastDisplay?.revision !== from) delete agent.lastDisplay;
  if (changed) {
    const draft = agent.writingName ?? agent.confirmName ?? agent.failedName ?? agent.pausedName;
    if (agent.writingName || interrupted || previous !== observation.save?.id) {
      const value = draft?.value ?? agent.pendingName;
      const target = draft?.id ?? agent.pendingTarget ?? agent.conversation?.id;
      if (target === previous && value) agent.heldName = { id: previous, value };
    }
    delete agent.restoredName;
    delete agent.pendingName;
    delete agent.failedName;
    delete agent.confirmName;
    delete agent.pausedName;
    delete agent.pendingTarget;
    delete agent.pendingBlank;
    delete agent.identified;
  }
  if (agent.save?.retry !== observation.save?.retry ||
      agent.save?.failedAt !== observation.save?.failedAt) delete agent.retryError;
  if (changed || observation.save?.state !== "unknown" ||
      agent.save?.awaitingRecord !== observation.save?.awaitingRecord) delete agent.linkProbe;
  agent.save = observation.save;
  agent.conversation = observation.conversation;
  offerHeldName(agent);
}

function offerHeldName(agent) {
  // Never re-submit an interrupted write. Only offer a new confirmation on
  // a verified return to its original conversation in this same process.
  const held = agent.heldName;
  if (held && !agent.pendingName && agent.save?.state === "saved" && agent.save.id === held.id &&
      agent.conversation?.id === held.id) {
    delete agent.heldName;
    const current = agent.conversation.name ?? "";
    if (current !== held.value) agent.confirmName = { ...held, previous: current };
  }
}

export function draftAction(agent) {
  if (agent.pendingName && agent.pendingName === agent.conversation?.name) return "unchanged";
  if (agent.restoredName) return "confirm";
  if (agent.name !== "Codex") return agent.pendingTarget === agent.save.id && agent.pendingTarget
    ? "check-age" : "confirm";
  if (agent.save.manual || agent.save.recovered) return "confirm";
  if (agent.pendingTarget) return agent.pendingTarget === agent.save.id ? "apply" : "confirm";
  // A clear or another report between the blank prompt and the first
  // confirmed ID makes even a recently created conversation ambiguous.
  return agent.pendingBlank != null && agent.save.revision === agent.pendingBlank + 1
    ? "check-age" : "confirm";
}

// Only re-check the identity reported by the same foreground execution.
// The existing process-based discovery path handles tabs without an ID.
export function recheckLink(agent, verify, retry = false) {
  const save = agent?.save;
  if (save?.state !== "unknown" || !save.id || save.failedAt != null) return;
  const previous = agent.linkProbe;
  if (previous?.id === save.id && previous.revision === save.revision &&
      (previous.running || !retry)) return previous.result;
  const probe = agent.linkProbe = { id: save.id, revision: save.revision, running: true };
  probe.result = verify(save).finally(() => { probe.running = false; });
  return probe.result;
}

// Restoring a draft never authorizes another write, even when the old
// WebView disappeared between sending the request and receiving its reply.
export function restoreNameDraft(item, agent) {
  const draft = item.nameDraft;
  if (draft?.agent === agent.name && draft.value) {
    if (draft.id) agent.heldName = { id: draft.id, value: draft.value };
    else {
      agent.pendingName = draft.value;
      agent.restoredName = true;
    }
    delete item.nameDraft;
    offerHeldName(agent);
  } else if (agent.name === "Codex" && item.codexDraft) {
    agent.pendingName = item.codexDraft;
    agent.restoredName = true;
    delete item.codexDraft;
  }
}

export function saveView(agent, observed) {
  const save = observed ? agent.save : null;
  const state = agent.retryError?.missing ? "unknown"
    : save?.state === "unknown" && save.id ? "record"
    : save?.state === "unknown" && save.canAssign ? "choose"
    : save?.state === "saved" && save.manual ? "manual" : save?.state ?? "unknown";
  const retry = state === "failed" && save.retry;
  const name = agent.confirmName ? "name_confirm"
    : agent.failedName && agent.failedName.id === agent.save?.id ? "name_failed"
    : agent.pendingName || agent.savingName ? "name_pending"
    : agent.pausedName ? "name_paused"
    : agent.heldName && checkingLink(agent) ? "name_held" : null;
  const find = ["failed", "unknown", "record", "choose"].includes(state) ||
    (state === "last" && save.canAssign);
  return { state, name, action: retry ? "retry" : find ? "find" : null };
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
  if (agent?.name !== "Codex" || !save?.canAssign || save.manualOnly || save.id || save.state !== "unknown") return;
  if (agent.probe?.revision === save.revision && (!retry || agent.probe.running)) return agent.probe.result;
  const attempt = { revision: save.revision, running: true };
  agent.probe = attempt;
  attempt.result = probe({
    terminal: agent.terminalId, pid: agent.pid, started: agent.started, revision: save.revision,
  }).finally(() => { attempt.running = false; });
  return attempt.result;
}
