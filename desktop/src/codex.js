import { Channel, invoke } from "@tauri-apps/api/core";
import { addActionGroup, createActionMenu } from "./controls.js";
import { bindText, renderMessage, t, translateTree } from "./i18n.js";

function statusLabel({ kind, detail }) {
  if (kind === "turn") {
    if (["completed", "failed", "interrupted", "finished"].includes(detail)) {
      return t("codex.turn_" + detail);
    }
    return t("codex.turn_other", { detail });
  }
  return t("codex." + kind, { detail });
}

export function createCodexPanel(workspace, onRequests) {
  const panel = document.createElement("section");
  panel.className = "codex-panel";
  panel.hidden = true;
  panel.innerHTML = `
    <div class="codex-toolbar">
      <span class="codex-state" role="status"></span>
      <button type="button" class="start-codex" data-i18n="codex.start">Start Codex</button>
      <button type="button" class="end-codex" hidden data-i18n="codex.end">End Codex</button>
    </div>
    <pre class="codex-transcript" aria-label="Codex conversation" data-i18n-aria="codex.conversation" tabindex="0"></pre>
    <form class="codex-message" hidden>
      <textarea rows="2" aria-label="Codex message" data-i18n-aria="codex.message" placeholder="Message Codex" data-i18n-placeholder="codex.message_placeholder" required></textarea>
      <button type="submit" data-i18n="codex.send_message">Send message</button>
    </form>
    <form class="codex-request" hidden>
      <h3></h3>
      <pre class="request-details"></pre>
      <div class="request-actions">
        <input aria-label="Answer" data-i18n-aria="codex.answer_label" placeholder="Your answer" data-i18n-placeholder="codex.answer_placeholder" required />
        <button type="submit" value="answer" data-i18n="codex.send_answer">Send answer</button>
        <button type="submit" value="decline" hidden data-i18n="codex.decline">Decline</button>
        <button type="submit" value="accept" hidden data-i18n="codex.approve">Approve</button>
      </div>
      <p class="request-error" role="alert" hidden></p>
    </form>`;
  const query = (selector) => panel.querySelector(selector);
  const state = query(".codex-state");
  const begin = query(".start-codex");
  const end = query(".end-codex");
  const sessionActions = createActionMenu(t("codex.more"), { icon: "more", name: t("codex.session_actions") });
  sessionActions.trigger.dataset.i18nIcon = "codex.session_actions";
  sessionActions.popover.dataset.i18nAria = "codex.session_actions";
  sessionActions.container.hidden = true;
  end.hidden = false;
  query(".codex-toolbar").append(sessionActions.container);
  addActionGroup(sessionActions.popover, t("codex.session"), end);
  sessionActions.popover.querySelector("strong").dataset.i18n = "codex.session";
  translateTree(panel);
  const transcript = query(".codex-transcript");
  const message = query(".codex-message");
  const messageInput = message.querySelector("textarea");
  const request = query(".codex-request");
  const answer = request.querySelector("input");
  const send = request.querySelector('[value="answer"]');
  const approve = request.querySelector('[value="accept"]');
  const decline = request.querySelector('[value="decline"]');
  const error = query(".request-error");
  let active;
  let openedKey;
  let receiving = false;
  let stateMessage = { key: "codex.not_started" };

  function renderState() {
    const { key, status, detail } = stateMessage;
    state.textContent = t(key, { detail, status: status ? statusLabel(status) : "" });
  }

  function setState(key, args) {
    stateMessage = { key, ...args };
    renderState();
    onRequests();
  }
  renderState();

  function append(text) {
    transcript.append(document.createTextNode(text));
    transcript.scrollTop = transcript.scrollHeight;
  }

  function appendMessages(messages, leading = "") {
    const line = document.createElement("span");
    bindText(line, () => `${leading}${messages.map(renderMessage).join("\n")}\n`);
    transcript.append(line);
    transcript.scrollTop = transcript.scrollHeight;
  }

  function showError(text) {
    bindText(error, text ? () => renderMessage(text) : "");
    error.hidden = !text;
  }

  function showRequest(key) {
    const item = active?.requests.find((r) => r.key === key);
    if (openedKey !== key) {
      answer.value = "";
      showError();
    }
    openedKey = item?.key;
    request.hidden = !item;
    message.hidden = Boolean(item) || !active?.live;
    if (!item) return;
    const question = item.kind === "question";
    request.querySelector("h3").textContent = t(question ? "codex.question" : "codex.approval");
    const details = item.details.length ? item.details.map(renderMessage).join("\n") + "\n" : "";
    query(".request-details").textContent = details + (question ? t("codex.multiple_answers") : "");
    answer.hidden = send.hidden = !question;
    approve.hidden = decline.hidden = question;
    answer.required = question;
    send.disabled = approve.disabled = decline.disabled = receiving;
  }

  async function startCodex() {
    if (active?.live) return;
    const run = { live: true, requests: [], ready: false };
    active = run;
    transcript.textContent = "";
    setState("codex.starting");
    begin.hidden = true;
    sessionActions.container.hidden = false;
    end.disabled = true;
    message.querySelector("button").disabled = true;
    showRequest();
    const output = new Channel();
    output.onmessage = ({ event, data }) => {
      if (active !== run || !run.live) return;
      if (event === "text" || (event === "error" && typeof data === "string")) {
        append(data);
      } else if (event === "notice" || event === "error") {
        appendMessages([data]);
      } else if (event === "request" && data.length) {
        appendMessages(data);
      } else if (event === "status") {
        setState("codex.state", { status: data.status });
        run.ready = data.status.kind === "ready" || data.status.kind === "turn";
        message.querySelector("button").disabled = !run.ready || run.id === undefined;
      } else if (event === "pending") {
        run.requests = data;
        showRequest(run.requests.some(r => r.key === openedKey) ? openedKey : run.requests[0]?.key);
        onRequests();
      } else if (event === "ended") {
        finish(run, data);
      }
    };
    try {
      run.id = await invoke("start_codex", { workspace: workspace.id, output });
      if (run.live) {
        end.disabled = false;
        message.querySelector("button").disabled = !run.ready;
        onRequests();
      }
    } catch (cause) {
      finish(run, cause);
    }
  }

  function finish(run, cause) {
    if (active !== run) return;
    run.live = false;
    run.requests = [];
    setState(cause ? "codex.ended_with_error" : "codex.ended", { detail: cause });
    begin.hidden = false;
    sessionActions.container.hidden = true;
    showRequest();
    onRequests();
  }

  begin.addEventListener("click", startCodex);
  end.addEventListener("click", async () => {
    const run = active;
    if (!run?.live || run.id === undefined) return;
    end.disabled = true;
    try {
      await invoke("stop_codex", { workspace: workspace.id, session: run.id });
    } catch (cause) {
      if (active === run && run.live) {
        appendMessages([cause], "\n");
        end.disabled = false;
      }
    }
  });

  message.addEventListener("submit", async (event) => {
    event.preventDefault();
    const run = active;
    const text = messageInput.value.trim();
    if (!run?.live || !run.ready || run.id === undefined || !text) return;
    run.ready = false;
    message.querySelector("button").disabled = true;
    try {
      await invoke("send_codex_message", { workspace: workspace.id, session: run.id, text });
      if (active !== run) return;
      append(`\n› ${text}\n`);
      messageInput.value = "";
    } catch (cause) {
      if (active !== run) return;
      appendMessages([cause], "\n");
      if (run.live) {
        run.ready = true;
        message.querySelector("button").disabled = false;
      }
    }
  });

  request.addEventListener("submit", async (event) => {
    event.preventDefault();
    const run = active;
    const key = openedKey;
    if (receiving || !run?.live || run.id === undefined || key === undefined) return;
    const action = event.submitter?.value || "answer";
    const text = action === "answer" ? answer.value : action;
    receiving = true;
    showError();
    showRequest(key);
    try {
      await invoke("answer_codex_request", { workspace: workspace.id, session: run.id, key, text });
    } catch (cause) {
      if (active === run && openedKey === key) showError(cause);
    } finally {
      receiving = false;
      if (active === run && openedKey !== undefined) showRequest(openedKey);
    }
  });

  return {
    panel,
    start: startCodex,
    busy: () => receiving || (active?.live && active.id === undefined),
    running: () => active?.live,
    status: () => state.textContent,
    focus() {
      if (!panel.clientHeight) return;
      if (!request.hidden) (answer.hidden ? decline : answer).focus();
      else if (!message.hidden) messageInput.focus();
      else begin.focus();
    },
    async close() {
      if (active?.live) await invoke("stop_codex", {workspace: workspace.id, session: active.id});
      active = undefined;
      openedKey = undefined;
      answer.value = messageInput.value = transcript.textContent = "";
    },
    requests: () => active?.requests ?? [],
    session: () => active?.id,
    showRequest,
    refreshLanguage() {
      renderState();
      if (openedKey !== undefined) showRequest(openedKey);
    },
    dispose() { active = undefined; },
  };
}
