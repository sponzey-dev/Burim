import { Channel, invoke } from "@tauri-apps/api/core";
import { homeDir } from "@tauri-apps/api/path";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { attachTerminalIme } from "./terminal-ime.js";
import { bindTerminalLinks, terminalTarget, namedFileHost, linkWarning } from "./terminal-links.js";
import { agentTitle } from "./conversation-save.js";
import { bindTerminalFind } from "./terminal-find.js";
import { bindTerminalMenu } from "./terminal-menu.js";
import { bindCodexPromptSelection, bindTerminalCopy, bindTerminalCut } from "./terminal-prompt.js";
import { bindMessage, bindText, renderMessage, t } from "./i18n.js";
import { createCodexStatus } from "./agent-state.js";
import { confirmCodexRetry } from "./file-dialogs.js";

export function createTerminal(workspace, number, canInput, changed, shellExited, openLink) {
  const id = workspace.id;
  const panel = document.createElement("section");
  panel.className = "terminal-panel";
  panel.innerHTML = `<p class="agent-launch-error" role="alert" hidden></p>
    <div class="terminal-find" role="search" hidden>
      <input type="search"><span role="status"></span>
      <button type="button"></button><button type="button"></button><button type="button">×</button>
    </div>
    <div class="terminal-host"></div><div class="session-status" role="status" hidden><span></span><button></button><button></button></div>
    <div class="terminal-link-error" role="alert" hidden><span></span><button type="button">×</button></div>`;
  const [launchError, findBar, host, status, linkError] = panel.children;
  bindMessage(linkError.lastChild, "notifications.close", undefined, "aria-label");
  const warning = linkWarning(linkError);
  linkError.lastChild.onclick = () => { warning.hide(); focus(); };
  function reportLinkError(error) {
    if (disposed) return;
    bindText(linkError.firstChild, () => renderMessage(error));
    warning.show();
  }
  const [text, restart, retry] = status.children;
  bindMessage(restart, "ui.shell_restart");
  bindMessage(retry, "workspace_restore.codex_retry");
  const terminal = new Terminal({
    fontFamily: 'Menlo, "Courier New", monospace', fontSize: 13, cursorBlink: true,
    theme: { background: "#121a20", foreground: "#e6eff1", cursor: "#85e2ca" },
  });
  const fit = new FitAddon();
  terminal.loadAddon(fit);
  let run, cleanup, closeRequest, disposed = false, choosingRetry = false;
  const visible = () => Boolean(host.clientWidth && host.clientHeight && !disposed);
  const find = bindTerminalFind(findBar, terminal, () => visible() && canInput(), resize);
  function resize() {
    if (!visible() || !terminal.element) return;
    fit.fit();
    find.refresh();
  }
  const focus = find.focus;
  function report(error) {
    if (disposed) return;
    bindText(launchError, () => renderMessage(error));
    launchError.hidden = false;
  }
  function notice(key, values) {
    const canRetry = run.retry && !run.codex && !run.starting;
    if (!key && canRetry && run.retryFailed) key = "workspace_restore.codex_retry_exited";
    status.hidden = !key && !canRetry;
    bindMessage(text, key ?? (canRetry ? "workspace_restore.codex_installation_changed" : null), values);
    restart.hidden = !run.ended;
    retry.hidden = !canRetry;
    retry.disabled = choosingRetry;
  }
  const codexStatus = createCodexStatus(event => {
    if (event === "start" && (!run?.live || item.agent?.name !== "Codex" ||
        item.agent.terminalId !== run.id || !item.agentObserved)) {
      workspace.review?.invalidate(item);
      return;
    }
    if (event === "done" && run?.live && item.agent?.name === "Codex" &&
        item.agent.terminalId === run.id && item.agentObserved) {
      void invoke("refresh_agent_usage").catch(() => {});
    }
    workspace.review?.signal(item, event);
  });
  terminal.parser.registerOscHandler(7501, payload => {
    if (!run?.replaying) codexStatus.update(payload);
    return true;
  });
  // The PTY reader validates resume reports before sending output to xterm.
  terminal.parser.registerOscHandler(7577, () => true);
  function finishShell(current) {
    if (!current.starting && !disposed && current === run) shellExited();
  }
  async function start(codex = null, preserveOutput = false, candidate = null, projectAgent = null, location = null, attach = null) {
    if (disposed || run?.starting || (run?.live && !candidate)) return;
    const previous = run;
    if (projectAgent?.source) {
      item.recovery = projectAgent.resume;
      bindMessage(launchError, "agent_menu.history_verifying");
      launchError.hidden = false;
    }
    const current = run = {
      id: previous?.id, starting: true, codex: Boolean(codex || candidate),
      retryFailed: Boolean(previous?.codex && previous.retry),
    };
    codexStatus.reset();
    if (!preserveOutput) {
      terminal.reset();
      find.refresh();
    }
    notice(current.codex ? "workspace_restore.codex_starting" : projectAgent ? "agent_menu.starting" : "ui.shell_starting");
    resize();
    const output = new Channel();
    output.onmessage = ({ event, data }) => {
      if (disposed || current !== run || current.shellExited) return;
      if (event === "shellExited") {
        current.shellExited = true;
        current.live = false;
        finishShell(current);
        return;
      }
      if (current.ended) return;
      if (event === "codexLinked") {
        current.linked = true;
        if (current.sourceMissing) launchError.hidden = true;
        current.retry = false;
        if (item.recovery) {
          delete item.recovery;
          launchError.hidden = true;
        }
        if (current.live) notice(null);
        changed();
        return;
      }
      if (event === "replay") {
        // Do not answer past device queries or re-emit Codex status events.
        current.replaying = true;
        terminal.write(new Uint8Array(data), () => { current.replaying = false; });
      } else if (event === "output") terminal.write(new Uint8Array(data));
      else if (event === "ended") {
        current.ended = true;
        current.live = false;
        if (item.recovery && projectAgent?.kind === "codex") {
          delete item.recovery;
          report({ key: "agent_menu.history_resume_unconfirmed" });
        }
        notice(data ? "ui.shell_exited_with_detail" : "ui.shell_exited", { detail: data });
        changed();
        if (current.agent && !current.starting) void start(null, true);
      }
    };
    try {
      const { cols, rows } = terminal;
      current.ready = attach != null
        ? invoke("attach_terminal", { id, terminal: attach, cols, rows, output })
        : invoke("start_terminal", {
            id, number, cols, rows, output, codex, previous: previous?.id ?? null, candidate, projectAgent, location,
          });
      const result = await current.ready;
      current.id = result.terminal;
      current.codex = result.codex;
      current.agent = result.agent;
      current.retry ??= result.retry;
      if (disposed || current !== run || current.ended || current.shellExited) return;
      current.sourceMissing = result.source_missing && !current.linked;
      if (current.sourceMissing) report({key:"workspace_restore.codex_source_missing"});
      current.live = true;
      notice(null);
      resize();
      if (cols !== terminal.cols || rows !== terminal.rows) syncSize(terminal);
      if (canInput() && (document.activeElement === document.body || status.contains(document.activeElement))) focus();
    } catch (detail) {
      current.ended = true;
      if (projectAgent || location || attach != null) {
        throw detail;
      } else if (candidate && current === run && !disposed) {
        run = previous;
        notice("workspace_restore.codex_failed", { detail });
      } else if (current.codex) report({ key: "workspace_restore.codex_failed", args: { detail } });
      else notice("ui.shell_failed", { detail });
    } finally {
      current.starting = false;
      if (current === run && current.live) notice(null);
      if (current === run && current.ended && !current.codex && current.retry) {
        notice("ui.shell_exited");
      }
      changed();
      if (current.shellExited) finishShell(current);
      else if ((current.agent || (current.codex && !projectAgent)) && current.ended && current === run && !disposed) {
        await start(null, true);
      }
    }
  }
  restart.addEventListener("click", () => { if (!choosingRetry) void start(); });
  retry.addEventListener("click", async () => {
    if (choosingRetry || !run?.retry || !visible() || !canInput()) return;
    choosingRetry = true;
    retry.disabled = true;
    const current = run;
    try {
      const candidate = await invoke("codex_retry_candidate", { id, terminal: current.id });
      if (current !== run || !visible() || !canInput()) return;
      if (!await confirmCodexRetry(candidate.executable) || disposed || current !== run) return;
      await start(null, true, candidate);
    } catch (detail) {
      if (!disposed && current === run) notice("workspace_restore.codex_failed", { detail });
    } finally {
      choosingRetry = false;
      retry.disabled = false;
      if (canInput()) focus();
    }
  });
  let pending = Promise.resolve();
  terminal.onData((data) => {
    if (!visible() || !canInput() || !run?.live || run.replaying) return;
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
  const defaultName = () => t("ui.terminal") + " " + number;
  const item = {
    kind: "terminal", number, panel, terminal, codexStatus, launchError, resize, focus, defaultName,
    openFind: find.open, reportLinkError,
    name: () => {
      const agent = item.agent;
      const conversationName = run?.live && agent?.terminalId === run.id ? agentTitle(agent, t) : null;
      return conversationName ?? item.customName ?? defaultName();
    },
    terminalId: () => run?.id, running: () => run?.live, busy: () => run?.starting || choosingRetry,
    mount(codex, isCodexPrompt, projectAgent, location, attach) {
      terminal.open(host);
      bindMessage(terminal.textarea, "terminal.input", undefined, "aria-label");
      const unbindLinks = bindTerminalLinks(terminal, workspace.path, async (target, raw) => {
        if (!visible() || !canInput()) return;
        const origin = run;
        try {
          if (!target && namedFileHost(raw)) {
            const hostname = await invoke("terminal_hostname").catch(() => null);
            target = terminalTarget(raw, workspace.path, undefined, hostname);
          } else if (target?.external?.startsWith("~/")) {
            target = terminalTarget(raw, workspace.path, await homeDir());
          }
          if (origin !== run || !visible() || !canInput()) return;
          if (!target) return reportLinkError({ key: "editor.preview_web_blocked" });
          warning.hide();
          await openLink(target);
        } catch (error) {
          if (origin === run && visible() && canInput()) reportLinkError(error);
        }
      });
      const inPrompt = () => visible() && canInput() && run?.live && isCodexPrompt();
      const prompt = bindCodexPromptSelection(terminal, inPrompt);
      const writeClipboard = text => invoke("copy_terminal_selection", { text });
      const unbindCopy = bindTerminalCopy(terminal, () => visible() && canInput(), inPrompt,
        text => writeClipboard(text).catch(report));
      const ime = attachTerminalIme(terminal, prompt.selectAll);
      const unbindCut = bindTerminalCut(terminal,
        () => prompt.canEdit() && !ime.hasPendingInput() && item.agent, writeClipboard, report);
      const unbindMenu = bindTerminalMenu(host, terminal, {
        session: () => visible() && canInput() && run, prompt, ime,
        cut: unbindCut, copy: unbindCopy, read: () => invoke("terminal_paste_text"), report,
      });
      cleanup = () => {
        unbindMenu();
        unbindCut();
        unbindCopy();
        unbindLinks();
        ime.dispose();
        prompt.dispose();
      };
      observer.observe(host);
      if (canInput()) focus();
      return start(codex, false, null, projectAgent, location, attach);
    },
    close() {
      if (run?.id == null) return;
      closeRequest ??= invoke("close_terminal", { id, terminal: run.id }).catch(error => {
        closeRequest = undefined;
        throw error;
      });
      return closeRequest;
    },
    dispose() {
      warning.hide();
      codexStatus.reset();
      disposed = true;
      observer.disconnect();
      cleanup?.();
      find.dispose();
      terminal.dispose();
    },
  };
  return item;
}
