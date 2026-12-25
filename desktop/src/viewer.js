import { invoke } from "@tauri-apps/api/core";
import { bindMessage } from "./i18n.js";
import { fileView } from "./document-preview.js";
import { affectsDocument } from "./editor-refresh.js";
import { breadcrumbs } from "./breadcrumbs.js";
import { addDocumentRefresh } from "./controls.js";

export async function createViewer(workspace, path) {
  const panel = document.createElement("section");
  panel.className = "editor-panel document-viewer";
  panel.innerHTML = `
    <div class="editor-toolbar">
      <span class="editor-path"></span>
      <span class="page-controls"><button>‹</button> <output></output> <button>›</button></span>
      <button>−</button><button>100%</button><button>+</button><button></button>
    </div>
    <div class="view-content" tabindex="0"></div>`;
  const [prev, next, minus, actual, plus, fit] = panel.querySelectorAll("button");
  const surface = panel.querySelector(".view-content");
  const pages = panel.querySelector(".page-controls");
  const output = pages.querySelector("output");
  const title = panel.querySelector(".editor-path");
  let page = 1, count = 1, scale, image, generation = 0, locked, disposed;
  let loading, pending, turningTo;
  const label = (button, key) => {
    for (const attr of ["title", "aria-label"]) bindMessage(button, key, {}, attr);
  };
  label(prev, "view.prev");
  label(next, "view.next");
  label(minus, "view.out");
  label(plus, "view.in");
  bindMessage(fit, "view.fit");
  function zoom(value) {
    if (!image) return;
    scale = value && Math.max(.125, Math.min(8, value));
    image.style.width = scale ? Math.round(image.naturalWidth * scale) + "px" : "";
    surface.classList.toggle("fit", !scale);
    fit.setAttribute("aria-pressed", String(!scale));
    actual.setAttribute("aria-pressed", String(scale === 1));
    minus.disabled = scale === .125;
    plus.disabled = scale === 8;
  }
  const ratio = () => scale || image?.clientWidth / image?.naturalWidth || 1;
  minus.onclick = () => zoom(ratio() / 1.25);
  plus.onclick = () => zoom(ratio() * 1.25);
  actual.onclick = () => zoom(1);
  fit.onclick = () => zoom();
  prev.onclick = () => load(page - 1);
  next.onclick = () => load(page + 1);

  function load(number, initial = false, refresh = false) {
    if (disposed || locked) return;
    // Follow a page turn already in flight. Collapse a burst to its last read.
    if (refresh && pending) return loading;
    if (refresh && turningTo != null) {
      number = turningTo;
      refresh = false;
    }
    pending = { number, initial, refresh, ticket: ++generation };
    return loading ??= drain();
  }
  async function drain() {
    try {
      while (pending && !disposed && !locked) {
        const request = pending;
        pending = undefined;
        turningTo = request.refresh ? undefined : request.number;
        await renderPage(request);
        turningTo = undefined;
      }
    } finally {
      loading = undefined;
    }
  }
  async function renderPage({ number, initial, refresh, ticket }) {
    const kind = fileView(path);
    pages.hidden = kind !== "pdf";
    prev.disabled = next.disabled = true;
    const args = { id: workspace.id, path };
    try {
      const [src, total] = kind === "pdf"
        ? await invoke("editor_pdf_page", { ...args, page: number }) ?? []
        : [kind && await invoke("editor_preview_image", args), 1];
      if (ticket !== generation) return;
      if (!src) throw new Error();
      const decoded = new Image();
      decoded.alt = path;
      decoded.src = src;
      await decoded.decode();
      if (ticket !== generation) return;
      image = decoded;
      page = Math.min(number, total);
      count = total;
      output.textContent = page + " / " + count;
      surface.replaceChildren(image);
      zoom(scale);
      if (!refresh) surface.scrollTo(0, 0);
    } catch {
      if (ticket !== generation) return;
      const key = kind === "pdf" ? "view.pdf_failed" : "terminal.image_failed";
      if (initial) throw {key, args: {path}};
      const warning = document.createElement("p");
      bindMessage(warning, key, {path});
      surface.replaceChildren(warning);
      image = undefined;
      output.textContent = "—";
    } finally {
      if (ticket === generation) {
        prev.disabled = !image || page <= 1;
        next.disabled = !image || page >= count;
      }
    }
  }
  breadcrumbs(title, workspace, path);
  await load(1, true);
  addDocumentRefresh(panel.querySelector(".editor-toolbar"), () => load(page, false, true));
  return {
    kind: "viewer", panel, get path() { return path; },
    name() {
      const base = path.split("/").at(-1);
      return workspace.items.some(i => i.path !== path && i.path?.split("/").at(-1) === base) ? path : base;
    },
    dirty: () => false, busy: () => Boolean(locked),
    focus: () => surface.focus({preventScroll: true}),
    lockPath(value) {
      locked = value;
      if (locked) { generation++; pending = turningTo = undefined; }
      else void load(page, false, true);
    },
    moved(next) { path = next; breadcrumbs(title, workspace, path); },
    refreshDisk(paths) {
      if (!paths || affectsDocument([path], paths)) return load(page, false, true);
    },
    dispose() {
      disposed = true;
      generation++;
      image?.removeAttribute("src");
      image = undefined;
      surface.replaceChildren();
    },
  };
}
