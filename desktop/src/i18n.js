import en from "../../src/i18n/en.json" with { type: "json" };
import ko from "../../src/i18n/ko.json" with { type: "json" };

let current = "en";
const bindings = new WeakMap();

export function t(key, values = {}) {
  const catalog = current === "ko" ? ko : en;
  const message = Object.hasOwn(catalog, key) ? catalog[key]
    : Object.hasOwn(en, key) ? en[key] : catalog["message.unavailable"];
  return message.replace(/{(\w+)}/g, (token, name) =>
    Object.hasOwn(values, name) ? renderMessage(values[name]) : token);
}

export function renderMessage(message) {
  if (message && typeof message.key === "string") return t(message.key, message.args);
  return String(message ?? "");
}

export function profileName(profile) {
  return String(profile).toLowerCase() === "work" ? t("ui.work") : t("ui.personal");
}

export function setLocale(locale) {
  current = locale === "ko" ? "ko" : "en";
  document.documentElement.lang = current;
  translateTree(document);
  document.dispatchEvent(new Event("burim-language-changed"));
}

export function bindMessage(target, key, values, attribute = "") {
  bindText(target, key ? () => t(key, values) : "", attribute);
}

export function bindText(target, render, attribute = "") {
  if (!bindings.has(target)) bindings.set(target, new Map());
  const messages = bindings.get(target);
  const translated = typeof render === "function";
  if (translated) messages.set(attribute, render);
  else messages.delete(attribute);
  target.toggleAttribute?.("data-i18n-bound", messages.size > 0);
  applyMessage(target, attribute, translated ? render() : render);
}

function applyMessage(target, attribute, message) {
  if (attribute) target.setAttribute(attribute, message);
  else target.textContent = message;
}

export function translateTree(root) {
  for (const target of root.querySelectorAll("[data-i18n-bound]")) {
    for (const [attribute, render] of bindings.get(target) ?? []) {
      applyMessage(target, attribute, render());
    }
  }
  for (const target of root.querySelectorAll("[data-i18n]")) {
    const label = t(target.dataset.i18n);
    const text = Array.from(target.childNodes).find((node) => node.nodeType === Node.TEXT_NODE);
    if (text) {
      text.data = label;
    } else {
      target.append(document.createTextNode(label));
    }
  }
  for (const [kind, attribute] of [
    ["aria", "aria-label"],
    ["placeholder", "placeholder"],
    ["title", "title"],
  ]) {
    for (const target of root.querySelectorAll("[data-i18n-" + kind + "]")) {
      target.setAttribute(attribute, t(target.getAttribute("data-i18n-" + kind)));
    }
  }
  for (const button of root.querySelectorAll("[data-i18n-icon]")) {
    const label = t(button.dataset.i18nIcon);
    button.setAttribute("aria-label", label);
    const shortcut = button.dataset.i18nShortcut;
    button.title = shortcut ? label + " (" + shortcut + ")" : label;
  }
}
