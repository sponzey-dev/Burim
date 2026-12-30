import { isHtml } from "./html-preview.js";
import { isMarkdown } from "./markdown.js";

export function fileView(path) {
  if (/\.pdf$/i.test(path)) return "pdf";
  if (/\.(png|jpe?g|webp|gif)$/i.test(path)) return "image";
}

export const hasPreview = path => isHtml(path) || /\.(svg|csv|json)$/i.test(path);

export const hasTextPreview = path => isMarkdown(path) || hasPreview(path);

// Bound DOM work independently of the editor's byte limit.
const limit = 30000;
export function csvRows(text) {
  const rows = [];
  let row = [], field = "", quoted = false, closed = false, count = 0;
  const push = () => {
    if (++count > limit) throw new RangeError();
    row.push(field);
    field = "";
    closed = false;
  };
  for (let i = text.startsWith("\ufeff") ? 1 : 0; i < text.length; i++) {
    const c = text[i];
    if (quoted) {
      if (c !== '"') field += c;
      else if (text[i+1] === '"') { field += c; i++; }
      else { quoted = false; closed = true; }
    } else if (c === ",") push();
    else if (c === "\n" || c === "\r") {
      push();
      rows.push(row);
      row = [];
      if (c === "\r" && text[i+1] === "\n") i++;
    } else if (closed) throw new SyntaxError();
    else if (c === '"' && !field) quoted = true;
    else if (c === '"') throw new SyntaxError();
    else field += c;
  }
  if (quoted) throw new SyntaxError();
  if (row.length || field || closed) { push(); rows.push(row); }
  return rows;
}

export function jsonTree(text) {
  // Validate first, then read the original tokens so long numbers, duplicate
  // keys and string escapes are not normalized by object conversion.
  JSON.parse(text);
  const tokens = text.matchAll(/"(?:\\.|[^"\\])*"|[{}[\]]|[^\s,:"{}[\]]+/g);
  const take = () => tokens.next().value?.[0];
  let count = 0;
  function node(value, depth) {
    if (++count > limit || depth > 150) throw new RangeError();
    if (value !== "{" && value !== "[") return {value};
    const object = value === "{", children = [];
    for (let token = take(); token !== (object ? "}" : "]"); token = take()) {
      const key = object ? token : children.length;
      children.push({key, ...node(object ? take() : token, depth + 1)});
    }
    return {value: object ? "{}" : "[]", children};
  }
  return node(take(), 0);
}

export function safeSvg(text) {
  return !/<!DOCTYPE|<!ENTITY|<\?xml-stylesheet|<\s*(?:[\w.-]+:)?(?:script|foreignObject|animate\w*|set)\b|\son[\w-]+\s*=|\b(?:href|src|xml:base)\s*=\s*(?!["']#)\S|@import|url\(\s*["']?(?!["']?#)|\\|&#/i.test(text);
}

function jsonRow({key, children, value}, root = false) {
  const row = document.createElement(children ? "details" : "div");
  const label = children ? document.createElement("summary") : row;
  label.textContent = (root ? "" : key + ": ") + value;
  if (children) {
    row.append(label);
    label.append("  (" + children.length + ")");
    const expand = () => {
      if (row.open && row.childElementCount === 1) {
        for (const child of children) row.append(jsonRow(child));
      }
    };
    row.ontoggle = expand;
    row.open = root;
    expand();
  }
  return row;
}

export function renderDocument(preview, path, text, bind) {
  try {
    if (/\.json$/i.test(path)) {
      const root = jsonRow(jsonTree(text), true);
      root.className = "json-tree";
      preview.append(root);
    } else if (/\.csv$/i.test(path)) {
      const table = document.createElement("table");
      table.className = "csv-table";
      for (const fields of csvRows(text)) {
        const row = table.insertRow();
        for (const field of fields) row.insertCell().textContent = field;
      }
      preview.append(table);
    } else {
      if (!safeSvg(text)) throw new SyntaxError();
      const xml = new DOMParser().parseFromString(text, "image/svg+xml");
      if (xml.documentElement.localName !== "svg" || xml.querySelector("parsererror")) throw new SyntaxError();
      const image = new Image();
      image.alt = path;
      image.onerror = () => {
        if (image.parentNode !== preview) return;
        const reason = document.createElement("p");
        bind(reason, "view.svg_failed");
        image.replaceWith(reason);
      };
      image.src = "data:image/svg+xml;charset=utf-8," + encodeURIComponent(text);
      preview.append(image);
    }
  } catch (error) {
    const reason = document.createElement("p");
    bind(reason, error instanceof RangeError ? "view.limit" : /\.json$/i.test(path)
      ? "view.json_failed" : /\.csv$/i.test(path) ? "view.csv_failed" : "view.svg_failed");
    preview.replaceChildren(reason);
  }
}
