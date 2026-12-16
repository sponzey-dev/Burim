import { Channel, invoke } from "@tauri-apps/api/core";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { attachTerminalIme } from "./terminal-ime.js";
import { bindMessage, t } from "./i18n.js";

export function createTerminal(workspace, number, canInput, report, changed) {
  const id = workspace.id;
  const panel = document.createElement("section");
  panel.className = "terminal-panel";
  panel.innerHTML = '<div class="terminal-host"></div><div class="session-status" role="status" hidden><span></span><button></button></div>';
  const [host, status] = panel.children;
  const [text, restart] = status.children;
  bindMessage(restart, "ui.shell_restart");
  const terminal = new Terminal({
    fontFamily: 'Menlo, "Courier New", monospace', fontSize: 13, cursorBlink: true,
    theme: { background: "#121a20", foreground: "#e6eff1", cursor: "#85e2ca" },
  });
  const fit = new FitAddon();
  terminal.loadAddon(fit);
  let run, cleanup, disposed = false;
  const visible = () => Boolean(host.clientWidth && host.clientHeight && !disposed);
  function resize() {
    if (visible() && terminal.element) fit.fit();
  }
  function focus() {
    if (visible() && canInput()) terminal.focus();
  }
  function notice(key, values) {
    status.hidden = !key;
    bindMessage(text, key, values);
    restart.hidden = run.starting && !run.ended;
  }
  async function start() {
    if (disposed || run?.starting || run?.live) return;
    const previous = run?.id;
    const current = run = { starting: true };
    terminal.reset();
    notice("ui.shell_starting");
    resize();
    const output = new Channel();
    output.onmessage = ({ event, data }) => {
      if (disposed || current !== run || run.ended) return;
      if (event === "output") terminal.write(new Uint8Array(data));
      else {
        run.ended = true;
        run.live = false;
        notice(data ? "ui.shell_exited_with_detail" : "ui.shell_exited", { detail: data });
        changed();
      }
    };
    try {
      if (previous != null) await invoke("close_terminal", { id, terminal: previous });
      const { cols, rows } = terminal;
      current.id = await invoke("start_terminal", { id, cols, rows, output });
      if (disposed || current !== run || run.ended) return;
      current.live = true;
      notice(null);
      resize();
      if (cols !== terminal.cols || rows !== terminal.rows) syncSize(terminal);
      focus();
    } catch (detail) {
      current.ended = true;
      notice("ui.shell_failed", { detail });
    } finally {
      current.starting = false;
      changed();
    }
  }
  restart.addEventListener("click", start);
  let pending = Promise.resolve();
  terminal.onData((data) => {
    if (!visible() || !canInput() || !run?.live) return;
    const current = run;
    pending = pending.then(() => {
      if (!disposed && current === run && current.live) {
        return invoke("write_terminal", { id, terminal: current.id, data });
      }
    }).catch(report);
  });
  function syncSize({ cols, rows }) {
    if (run?.live && visible()) invoke("resize_terminal", { id, terminal: run.id, cols, rows }).catch(report);
  }
  terminal.onResize(syncSize);
  const observer = new ResizeObserver(resize);
  return {
    kind: "terminal", number, panel, terminal, resize, focus, name: () => t("ui.terminal") + " " + number,
    terminalId: () => run?.id, running: () => run?.live, busy: () => run?.starting,
    mount() {
      terminal.open(host);
      bindMessage(terminal.textarea, "terminal.input", undefined, "aria-label");
      cleanup = attachTerminalIme(terminal);
      observer.observe(host);
      return start();
    },
    async close() {
      if (run?.id != null) await invoke("close_terminal", { id, terminal: run.id });
    },
    dispose() {
      disposed = true;
      observer.disconnect();
      cleanup?.();
      terminal.dispose();
    },
  };
}
