import { markdownTarget } from "./markdown.js";

export const isHtml = path => /\.html?$/i.test(path);

// Resolve references against the document folder, never against the app URL.
export function pageAsset(path, raw) {
  const ref = raw?.trim().split(/[?#]/, 1)[0];
  if (!ref || ref.startsWith("//")) return;
  return markdownTarget(ref.startsWith("/") ? "" : path, ref.replace(/^\//, ""))?.path;
}

const policy = "default-src 'none'; style-src 'unsafe-inline'; img-src data:; base-uri 'none'; form-action 'none'";

export function renderHtml(preview, path, text, { assets, load, bind }) {
  // Parse in a document with no browsing context. Never attach project nodes
  // to the application document, even temporarily.
  const doc = document.implementation.createHTMLDocument("");
  doc.documentElement.innerHTML = text;
  for (const node of doc.querySelectorAll("script,base,meta,iframe,frame,object,embed,portal,source,template")) node.remove();
  for (const link of doc.querySelectorAll("a,area")) {
    link.removeAttribute("href");
    link.removeAttribute("xlink:href");
  }
  const csp = doc.createElement("meta");
  csp.httpEquiv = "Content-Security-Policy";
  csp.content = policy;
  doc.head.prepend(csp);

  const frame = document.createElement("iframe");
  frame.setAttribute("sandbox", "");
  frame.referrerPolicy = "no-referrer";
  bind(frame, "editor.html_page", undefined, "title");
  preview.append(frame);

  const resources = new Map();
  function add(target, apply) {
    if (!target || (resources.size >= 128 && !resources.has(target))) return;
    if (!resources.has(target)) resources.set(target, []);
    resources.get(target).push(apply);
  }
  for (const link of doc.querySelectorAll("link")) {
    const target = pageAsset(path, link.getAttribute("href"));
    if (!link.relList?.contains("stylesheet") || !/\.css$/i.test(target)) {
      link.remove();
      continue;
    }
    const style = doc.createElement("style");
    if (link.media) style.media = link.media;
    link.replaceWith(style);
    add(target, css => { style.textContent = (css ?? "").replace(/<\/style/gi, "<\\/style"); });
  }
  for (const img of doc.querySelectorAll("img")) {
    img.removeAttribute("srcset");
    const src = img.getAttribute("src");
    if (/^data:image\/(png|jpeg|gif|webp);base64,/i.test(src)) continue;
    img.removeAttribute("src");
    const target = pageAsset(path, src);
    if (/\.(png|jpe?g|gif|webp)$/i.test(target)) {
      add(target, data => data ? img.setAttribute("src", data) : img.removeAttribute("src"));
    }
  }

  let revision = 0;
  async function refresh() {
    const current = ++revision;
    // Limit the aggregate inline data in the page, including repeated images.
    let remaining = 16 * 1024 * 1024;
    for (const [target, updates] of resources) {
      const data = remaining > 0 ? await load(target).catch(() => null) : null;
      if (current !== revision || assets.get(target) !== refresh) return;
      remaining -= (data?.length ?? 0) * updates.length;
      for (const apply of updates) apply(remaining >= 0 ? data : null);
    }
    const page = "<!doctype html>" + doc.documentElement.outerHTML;
    if (frame.srcdoc !== page) frame.srcdoc = page;
  }
  for (const target of resources.keys()) assets.set(target, refresh);
  void refresh();
}
