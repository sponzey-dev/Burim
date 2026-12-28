import { marked } from "marked";
import { decodeLocalPath, unsafeLink, webTarget } from "./link-target.js";

export function isMarkdown(path) {
  return /\.(md|markdown)$/i.test(path);
}

export function markdownTarget(path, href) {
  if (unsafeLink.test(href)) return null;
  href = href.trim();
  if (/^https?:/i.test(href)) return webTarget(href) ?? null;
  if (!href || /^[/\\]|^[a-z][a-z\d+.-]*:/i.test(href)) return null;
  const hash = href.indexOf("#");
  try {
    const relative = decodeLocalPath(hash < 0 ? href : href.slice(0, hash));
    const fragment = hash < 0 ? "" : decodeURIComponent(href.slice(hash + 1));
    if (!relative) return { fragment };
    if (relative.startsWith("/") || unsafeLink.test(relative)) return null;
    const parts = path.split("/").slice(0, -1);
    for (const part of relative.split("/")) {
      if (part === "..") {
        if (!parts.length) return null;
        parts.pop();
      } else if (part && part !== ".") parts.push(part);
    }
    return parts.length ? { path: parts.join("/"), fragment } : null;
  } catch {
    return null;
  }
}

function slug(text) {
  return text.toLowerCase().trim().replace(/[^\p{L}\p{M}\p{N}\s_-]/gu, "").replace(/\s+/g, "-");
}

export function renderMarkdown(root, source, { path, openLink, loadImage, images = new Map() }) {
  // Use the lexer only. Document-provided markup is never passed to an HTML parser.
  const headings = new Map();
  const pictures = new Map();
  const make = tag => root.ownerDocument.createElement(tag);
  const headingId = text => {
    const base = slug(text) || "section";
    let id = base;
    for (let suffix = 1; headings.has(id); suffix++) id = `${base}-${suffix}`;
    return id;
  };
  const render = (container, tokens) => {
    for (const token of tokens) {
      const append = (tag, children = token.tokens ?? []) => {
        const node = make(tag);
        container.append(node);
        render(node, children);
        return node;
      };
      switch (token.type) {
        case "heading": {
          const node = append(`h${token.depth}`);
          const id = headingId(node.textContent ?? token.text);
          headings.set(id, node);
          break;
        }
        case "paragraph": append("p"); break;
        case "strong": append("strong"); break;
        case "em": append("em"); break;
        case "del": append("del"); break;
        case "blockquote": append("blockquote"); break;
        case "br": append("br"); break;
        case "hr": append("hr"); break;
        case "codespan": append("code").append(token.text); break;
        case "code": {
          const code = make("code");
          code.append(token.text);
          append("pre").append(code);
          break;
        }
        case "list": {
          const list = append(token.ordered ? "ol" : "ul");
          if (token.ordered && token.start !== 1) list.start = token.start;
          for (const item of token.items) {
            const li = make("li");
            if (item.task) li.append(item.checked ? "☑ " : "☐ ");
            render(li, item.tokens);
            list.append(li);
          }
          break;
        }
        case "table": {
          const table = append("table");
          for (const [part, rows] of [["thead", [token.header]], ["tbody", token.rows]]) {
            const section = make(part);
            table.append(section);
            for (const row of rows) {
              const tr = make("tr");
              section.append(tr);
              for (const cell of row) {
                const node = make(part === "thead" ? "th" : "td");
                if (cell.align) node.style.textAlign = cell.align;
                render(node, cell.tokens);
                tr.append(node);
              }
            }
          }
          break;
        }
        case "link": {
          const target = markdownTarget(path, token.href);
          if (!target) {
            render(container, token.tokens);
            break;
          }
          const link = append("button");
          link.type = "button";
          link.className = "markdown-link";
          link.onclick = () => openLink(target);
          break;
        }
        case "image": {
          const target = markdownTarget(path, token.href);
          if (!target?.path) {
            container.append(token.text);
            break;
          }
          const image = append("img");
          image.alt = token.text;
          if (!pictures.has(target.path)) pictures.set(target.path, []);
          pictures.get(target.path).push(image);
          break;
        }
        case "space": case "def": break;
        default:
          if (token.tokens?.length) render(container, token.tokens);
          else if (token.text) container.append(token.text);
      }
    }
  };
  render(root, marked.lexer(source, { gfm: true }));
  for (const [target, nodes] of pictures) {
    let revision = 0;
    const refresh = async () => {
      const request = ++revision;
      const url = await loadImage(target).catch(() => null);
      if (request !== revision || images.get(target) !== refresh) return;
      for (const image of nodes) {
        if (url) image.src = url;
        else image.removeAttribute("src"); // Keep the alt text and retry on recreation.
      }
    };
    images.set(target, refresh);
    void refresh();
  }
  return headings;
}
