import { foldedRanges, HighlightStyle, indentUnit, StreamLanguage, syntaxTree, unfoldEffect } from "@codemirror/language";
import { Decoration } from "@codemirror/view";
import { getStyleTags, tags } from "@lezer/highlight";

export const colors = HighlightStyle.define([
  { tag: [tags.keyword, tags.modifier], color: "#d7a3fa" },
  { tag: [tags.string, tags.special(tags.string), tags.monospace, tags.quote], color: "#b6de97" },
  { tag: [tags.number, tags.bool, tags.null, tags.literal, tags.atom], color: "#ffbf87" },
  { tag: [tags.typeName, tags.className, tags.namespace], color: "#ffd78c" },
  { tag: [tags.propertyName, tags.attributeName, tags.labelName], color: "#9bc9ff" },
  { tag: [tags.function(tags.variableName), tags.tagName, tags.heading, tags.link], color: "#72dfcc" },
  { tag: [tags.definition(tags.variableName), tags.special(tags.variableName)], color: "#9bc9ff" },
  { tag: tags.standard(tags.variableName), color: "#72dfcc" },
  { tag: [tags.comment, tags.meta], color: "#95a9b5" },
]);

const streams = new WeakMap();
const cFamily = new Map([
  ["c", "c"], ["h", "c"], ["cpp", "cpp"], ["cc", "cpp"], ["cxx", "cpp"], ["hpp", "cpp"],
  ["cs", "csharp"], ["java", "java"], ["kt", "kotlin"], ["kts", "kotlin"], ["dart", "dart"],
]);

function stream(parser) {
  if (!streams.has(parser)) streams.set(parser, StreamLanguage.define(parser));
  return streams.get(parser);
}

// Read a shebang only. Never interpret shell syntax or execute the file.
function format(path, text) {
  const name = path.slice(path.lastIndexOf("/") + 1);
  if (name === "Dockerfile") return "dockerfile";
  if (name === ".env" || name.startsWith(".env.")) return "dotenv";
  if (name.includes(".")) return name.slice(name.lastIndexOf(".") + 1).toLowerCase();
  if (!text.startsWith("#!")) return;
  const [command, arg, afterSplit] = text.slice(2, 512).split(/[\r\n]/, 1)[0].trim().split(/[ \t]+/, 3);
  const executable = command.split("/").pop();
  const interpreter = executable === "env" ? (arg === "-S" ? afterSplit : arg) : executable;
  if (/^python(?:[23](?:\.\d+)?)?$/.test(interpreter)) return "py";
  if (/^(?:sh|bash|zsh)$/.test(interpreter)) return "sh";
}

// These imports are local bundle chunks. A failed grammar must never block opening a file.
export async function loadSyntax(path, text = "") {
  const ext = format(path, text);
  try {
    if (cFamily.has(ext)) {
      const modes = await import("@codemirror/legacy-modes/mode/clike");
      return stream(modes[cFamily.get(ext)]);
    }
    switch (ext) {
      case "py": return (await import("@codemirror/lang-python")).python();
      case "sh": case "bash": case "zsh":
        return stream((await import("@codemirror/legacy-modes/mode/shell")).shell);
      case "yaml": case "yml": return (await import("@codemirror/lang-yaml")).yaml();
      case "toml": return stream((await import("@codemirror/legacy-modes/mode/toml")).toml);
      case "dotenv": return stream((await import("./editor-dotenv.js")).dotenv);
      case "swift": return stream((await import("@codemirror/legacy-modes/mode/swift")).swift);
      case "rb": return stream((await import("@codemirror/legacy-modes/mode/ruby")).ruby);
      case "php": return (await import("@codemirror/lang-php")).php();
      case "go": return stream((await import("@codemirror/legacy-modes/mode/go")).go);
      case "sql": return (await import("@codemirror/lang-sql")).sql();
      case "dockerfile": return stream((await import("@codemirror/legacy-modes/mode/dockerfile")).dockerFile);
      case "xml": return (await import("@codemirror/lang-xml")).xml();
      case "ini": return stream((await import("@codemirror/legacy-modes/mode/properties")).properties);
      case "js": case "mjs": case "cjs": case "jsx":
      case "ts": case "mts": case "cts": case "tsx":
        return (await import("@codemirror/lang-javascript")).javascript({
          typescript: /^(?:[cm]?ts|tsx)$/.test(ext), jsx: ext.endsWith("x"),
        });
      case "rs": return (await import("@codemirror/lang-rust")).rust();
      case "htm": case "html": return (await import("@codemirror/lang-html")).html();
      case "css": return (await import("@codemirror/lang-css")).css();
      case "json": return (await import("@codemirror/lang-json")).json();
      case "md": case "markdown": return (await import("@codemirror/lang-markdown")).markdown();
    }
  } catch (error) {
    console.warn("Editor syntax unavailable", error);
  }
  return [];
}

export function linePosition(doc, input) {
  const n = Number(input);
  return /^\d+$/.test(input) && n > 0 && n <= doc.lines ? doc.line(n).from : null;
}

export function expandRange(state, start, end) {
  const effects = [];
  foldedRanges(state).between(start, end, (from, to) => {
    if (from < end && to > start) effects.push(unfoldEffect.of({ from, to }));
  });
  return effects;
}

export function indentation(doc) {
  // Inspect only the beginning of a newly opened document, never reformat existing lines.
  let tabs = 0, spaces = 0, min = Infinity;
  for (const [prefix] of doc.slice(0, 16384).matchAll(/^[ \t]+(?=\S)/gm)) {
    if (prefix.startsWith("\t")) tabs++;
    else if (prefix.length >= 2) {
      spaces++;
      min = Math.min(min, prefix.length);
    }
  }
  return indentUnit.of(tabs > spaces ? "\t" : min === 4 ? "    " : "  ");
}

export function bracketDecorations(match, state) {
  const mark = Decoration.mark({ class: match.matched ? "cm-matchingBracket" : "cm-nonmatchingBracket" });
  const positions = match.end ? [match.start, match.end] : [match.start];
  // Plain scanning can pair punctuation in two separate comments or string literals.
  for (const { from } of positions) {
    const node = syntaxTree(state).resolveInner(from, 1);
    if (getStyleTags(node)?.tags.some(tag =>
      tag.set.includes(tags.comment) || tag.set.includes(tags.string))) return [];
  }
  return positions.map(({ from, to }) => mark.range(from, to));
}
