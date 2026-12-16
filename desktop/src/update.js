import { bindMessage, bindText, renderMessage, t, translateTree } from "./i18n.js";

const statusMessages = {
  current: "update.current",
  no_release: "update.no_release",
  no_download: "update.no_download",
};

const CHECK_INTERVAL = 30 * 60 * 1000;

export function createUpdateMonitor(fetchRelease, onAvailability, timers = globalThis) {
  let available;
  let pending;
  let timer;
  let lastFinished = -Infinity;

  function check() {
    if (pending) return pending;
    if (timer !== undefined) timers.clearTimeout(timer);
    pending = Promise.resolve().then(fetchRelease).then(result => {
      available = result.status === "available" ? result : undefined;
      onAvailability(available);
      return result;
    }).finally(() => {
      pending = undefined;
      lastFinished = timers.Date.now();
      timer = timers.setTimeout(() => { void check().catch(() => {}); }, CHECK_INTERVAL);
    });
    return pending;
  }

  return {
    check,
    checkWhenDue() {
      const elapsed = timers.Date.now() - lastFinished;
      if (elapsed >= CHECK_INTERVAL || elapsed < 0) return check().catch(() => {});
    },
    get available() {
      return available;
    },
  };
}

function localizedNotes(body, locale) {
  const [english, korean] = body.split(/^#{2,3}[ \t]+한국어[ \t]*$/m, 2);
  const selected = (locale === "ko" ? korean?.trim() : english.trim())
    || english.trim() || korean?.trim() || "";
  return selected
    .replace(/^#{2,3} (?:English|Burim [\d.]+ for macOS)[ \t]*\r?\n\r?\n?/, "")
    .replace(/^(?:#{1,6})[ \t]+/gm, "")
    .replace(/\*\*([^*\n]+)\*\*/g, "$1")
    .replace(/\[([^\]\n]+)\]\(https?:\/\/[^) \n]+\)/g, "$1")
    .replace(/^[-*][ \t]+/gm, "• ")
    .trim();
}

export function createUpdatePanel(template, invoke, checkRelease) {
  const panel = template.content.firstElementChild.cloneNode(true);
  translateTree(panel);
  const installed = panel.querySelector("#installed-version");
  const download = panel.querySelector("#download-version");
  const status = panel.querySelector("#update-status");
  const notes = panel.querySelector("#release-notes");
  const notesSection = notes.closest("section");
  const releaseLink = panel.querySelector("#release-link");
  const retry = panel.querySelector("#retry-update");
  const error = panel.querySelector("#update-error");
  let release;

  function showNotes() {
    if (!release) return;
    const text = localizedNotes(release.notes, document.documentElement.lang);
    if (text) bindText(notes, text);
    else bindMessage(notes, "update.no_notes");
  }

  function showResult(result) {
    if (!panel.isConnected || (release && release === result)) return;
    error.hidden = true;
    if (result.status === "available") {
      release = result;
      bindMessage(status, "update.available");
      bindMessage(download, "update.download_version", { version: release.version });
      releaseLink.href = release.url;
      download.hidden = notesSection.hidden = releaseLink.hidden = false;
      notes.scrollTop = 0;
      showNotes();
    } else {
      bindMessage(status, statusMessages[result.status] ?? "update.check_failed");
    }
  }

  async function check() {
    if (retry.disabled) return;
    retry.disabled = true;
    release = null;
    download.hidden = notesSection.hidden = releaseLink.hidden = error.hidden = true;
    releaseLink.removeAttribute("href");
    bindMessage(status, "update.checking");
    try {
      showResult(await checkRelease());
    } catch {
      if (panel.isConnected) bindMessage(status, "update.check_failed");
    } finally {
      retry.disabled = false;
    }
  }

  retry.addEventListener("click", check);
  document.addEventListener("burim-language-changed", showNotes);
  releaseLink.addEventListener("auxclick", (event) => event.preventDefault());
  releaseLink.addEventListener("click", async (event) => {
    event.preventDefault();
    if (!release) return;
    const selected = release;
    error.hidden = true;
    try {
      await invoke("update_open_release", { tag: selected.tag });
    } catch (message) {
      if (!panel.isConnected || release !== selected) return;
      bindText(error, () => renderMessage(message));
      error.hidden = false;
    }
  });

  return {
    panel,
    kind: "editor",
    name: () => t("update.title"),
    showResult,
    start(result) {
      void invoke("about_info").then(({ version }) => {
        if (!panel.isConnected) return;
        bindMessage(installed, "update.installed_version", { version });
        installed.hidden = false;
      }).catch(console.error);
      if (result) showResult(result);
      else void check();
    },
    dispose() {
      document.removeEventListener("burim-language-changed", showNotes);
    },
  };
}
