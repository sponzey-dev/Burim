// Inspect the live screen, never the user's scrollback or stored conversation.
export function classify(agent, lines) {
  const codex = agent === "Codex";
  if (!codex && agent !== "Claude Code") return "unknown";
  const screen = lines.map(s => s.trim()).filter(Boolean);
  const cursor = codex ? /^›(?:\s|$)/ : /^❯(?:\s|$)/;
  const index = screen.findLastIndex(line => cursor.test(line));
  if (index === -1) return "unknown";
  const footer = screen.slice(index + 1).join(" ");
  if (/^[›❯]\s*\d+[.)]/.test(screen[index]) &&
      /(?:esc to cancel|enter to confirm|enter to select)/i.test(footer)) return "input";
  if (index < screen.length - 5) return "unknown";
  if (codex) {
    const activity = screen.slice(Math.max(0, index - 3), index).join(" ");
    if (/[•◦]\s.*esc to interrupt/i.test(activity)) return "busy";
    if (/\? for shortcuts|^gpt-\S+ .*·/i.test(footer)) return "idle";
  } else if (/^─{3}/.test(screen[index + 1] ?? "")) {
    if (/esc to interrupt/i.test(footer)) return "busy";
    if (/^─{3}/.test(screen[index - 1] ?? "")) return "idle";
  }
  return "unknown";
}

export function terminalState(item) {
  if (!item.agent || !item.running()) return "unknown";
  const { buffer, rows } = item.terminal;
  const lines = [];
  for (let i = Math.max(0, rows - 18); i < rows; i++) {
    lines.push(buffer.active.getLine(buffer.active.baseY + i)?.translateToString(true) ?? "");
  }
  return classify(item.agent.name, lines);
}
