import { bindText, renderMessage } from "./i18n.js";

const defaults = { fontFamily: "Menlo, Monaco, 'Courier New', monospace", fontSize: 12 };

export function fontFamily(input, supports = value => CSS.supports("font-family", value)) {
  const name = input.trim();
  if (!name || /\b(?:var|env|attr)\s*\(/i.test(name)) return null;
  const family = name === defaults.fontFamily ? name : `${name}, ${defaults.fontFamily}`;
  return supports(family) ? family : null;
}

export function fontSize(input) {
  if (!/^[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?$/i.test(input.trim())) return null;
  const size = Number(input);
  return size >= 6 && size <= 100 ? size : null;
}

export function createEditorFontSettings(dialog, invoke, style, report) {
  let current = defaults;
  let saves = Promise.resolve();
  const fields = Array.from(dialog.querySelectorAll("[data-editor-font]"), input => ({
    input,
    key: input.dataset.editorFont,
    error: dialog.querySelector(`#${input.id}-error`),
    edit: 0,
  }));

  function apply(settings) {
    const family = fontFamily(settings.fontFamily);
    current = { ...settings, fontFamily: family ? settings.fontFamily : defaults.fontFamily };
    style.setProperty("--editor-font-family", family ?? defaults.fontFamily);
    style.setProperty("--editor-font-size", `${settings.fontSize}px`);
  }

  function showError(field, error) {
    field.error.hidden = !error;
    if (error) field.input.setAttribute("aria-invalid", "true");
    else field.input.removeAttribute("aria-invalid");
    bindText(field.error, error ? () => renderMessage(error) : "");
  }

  function validate(field) {
    const raw = field.input.value.trim();
    const isFamily = field.key === "fontFamily";
    const value = isFamily ? (fontFamily(raw) ? raw : null) : fontSize(raw);
    showError(field, value === null ? {
      key: isFamily ? "editor.font_family_invalid" : "editor.font_size_invalid",
    } : undefined);
    return value;
  }

  function commit(field) {
    const value = validate(field);
    if (value === null) return;
    const edit = ++field.edit;
    saves = saves.then(async () => {
      const settings = { ...current, [field.key]: value };
      try {
        if (current[field.key] !== value) {
          await invoke("save_editor_font", { settings });
          apply(settings);
        }
        if (field.edit === edit) field.input.value = current[field.key];
      } catch (error) {
        if (!dialog.open) report(error);
        else if (field.edit === edit) showError(field, error);
      }
    });
  }

  for (const field of fields) {
    field.input.addEventListener("input", () => {
      field.edit++;
      validate(field);
    });
    field.input.addEventListener("change", () => commit(field));
    field.input.addEventListener("keydown", event => {
      if (event.key === "Enter" && !event.isComposing && event.keyCode !== 229) {
        event.preventDefault();
        commit(field);
      }
    });
    dialog.querySelector(`[data-font-reset="${field.key}"]`).addEventListener("click", () => {
      field.input.value = defaults[field.key];
      commit(field);
    });
  }

  return {
    async load() {
      apply(await invoke("load_editor_font").catch(() => defaults));
    },
    open() {
      for (const field of fields) {
        field.input.value = current[field.key];
        showError(field);
      }
      dialog.showModal();
    },
  };
}
