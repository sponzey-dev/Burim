import { Channel, invoke } from "@tauri-apps/api/core";
import { addActionGroup, createActionMenu } from "./controls.js";

export function createCodexPanel(workspace, onRequests) {
  const panel = document.createElement("section");
  panel.className = "codex-panel";
  panel.hidden = true;
  panel.innerHTML = `
    <div class="codex-toolbar">
      <span class="codex-state" role="status">Codex has not started.</span>
      <button type="button" class="start-codex">Start Codex</button>
      <button type="button" class="end-codex" hidden>End Codex</button>
    </div>
    <pre class="codex-transcript" aria-label="Codex conversation" tabindex="0"></pre>
    <form class="codex-message" hidden>
      <textarea rows="2" aria-label="Codex message" placeholder="Message Codex" required></textarea>
      <button type="submit">Send message</button>
    </form>
    <form class="codex-request" hidden>
      <h3></h3>
      <pre class="request-details"></pre>
      <div class="request-actions">
        <input aria-label="Answer" placeholder="Your answer" required />
        <button type="submit" value="answer">Send answer</button>
        <button type="submit" value="decline" hidden>Decline</button>
        <button type="submit" value="accept" hidden>Approve</button>
      </div>
      <p class="request-error" role="alert" hidden></p>
    </form>`;
  const query = (selector) => panel.querySelector(selector);
  const state = query(".codex-state");
  const begin = query(".start-codex");
  const end = query(".end-codex");
  const sessionActions = createActionMenu("More actions", { icon: "more", name: "Codex session actions" });
  sessionActions.container.hidden = true;
  end.hidden = false;
  query(".codex-toolbar").append(sessionActions.container);
  addActionGroup(sessionActions.popover, "Session", end);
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

  function append(text) {
    transcript.append(document.createTextNode(text));
    transcript.scrollTop = transcript.scrollHeight;
  }

  function showError(text) {
    error.textContent = text || "";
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
    request.querySelector("h3").textContent = question ? "Codex question" : "Codex approval";
    query(".request-details").textContent = item.details
      .replace(/^Use \/answer followed by your answer\..*$/m, "Separate answers with | for multiple questions.")
      .replace(/^Use \/answer accept or \/answer decline\.$/m, "").trim();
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
    state.textContent = "Starting Codex…";
    begin.hidden = true;
    sessionActions.container.hidden = false;
    end.disabled = true;
    message.querySelector("button").disabled = true;
    showRequest();
    const output = new Channel();
    output.onmessage = ({ event, data }) => {
      if (active !== run || !run.live) return;
      if (event === "text" || event === "error") {
        append(data);
      } else if (event === "status") {
        state.textContent = `Codex · ${data}`;
        run.ready = data === "ready" || data.startsWith("turn ");
        message.querySelector("button").disabled = !run.ready || run.id === undefined;
      } else if (event === "pending") {
        run.requests = data;
        showRequest(openedKey);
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
        if (run.requests.length) onRequests();
      }
    } catch (cause) {
      finish(run, cause);
    }
  }

  function finish(run, cause) {
    if (active !== run) return;
    run.live = false;
    run.requests = [];
    state.textContent = cause ? `Codex ended · ${cause}` : "Codex ended.";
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
        append(`\n${cause}\n`);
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
      append(`\n› ${text}\n`);
      messageInput.value = "";
    } catch (cause) {
      append(`\n${cause}\n`);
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
      if (active === run && openedKey === key) showError(String(cause));
    } finally {
      receiving = false;
      if (active === run && openedKey !== undefined) showRequest(openedKey);
    }
  });

  return {
    panel,
    requests: () => active?.requests ?? [],
    session: () => active?.id,
    showRequest,
    dispose() { active = undefined; },
  };
}
