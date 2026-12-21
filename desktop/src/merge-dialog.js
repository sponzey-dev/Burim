import { lines } from "./file-merge.js";
import { t } from "./i18n.js";

function cell(line, number, changed) {
  const node = document.createElement("div");
  if (line == null) {
    node.className = "merge-gap";
    return node;
  }
  const gutter = document.createElement("small");
  gutter.textContent = number;
  const source = document.createElement("span");
  source.textContent = line.replace(/\n$/, "");
  if (!line.endsWith("\n")) {
    const end = document.createElement("em");
    end.textContent = t("merge.no_newline");
    source.append(end);
  }
  node.append(gutter, source);
  if (changed) node.className = changed;
  return node;
}

function showChanges(dialog, parts, onSelect) {
  const grid = dialog.querySelector(".review-grid");
  const changes = [];
  for (const part of parts) {
    const block = document.createElement("div");
    const mine = lines(part.mine), disk = lines(part.disk);
    if (!mine.length && !disk.length) block.textContent = t("merge.deleted");
    for (let i = 0; i < Math.max(mine.length, disk.length); i++) {
      const row = document.createElement("div");
      row.className = "review-pair";
      row.append(cell(mine[i], part.left+i, part.mine !== part.before && "old"),
        cell(disk[i], part.right+i, part.disk !== part.before && "new"));
      block.append(row);
    }
    if (part.changed) {
      const at = changes.length;
      changes.push({ part, block });
      block.className = "merge-change";
      if (part.conflict) block.classList.add("conflict");
      block.onclick = () => {
        if (!window.getSelection()?.toString()) select(at);
      };
    }
    grid.append(block);
  }
  let index = -1;
  const prev = dialog.querySelector(".merge-prev"), next = dialog.querySelector(".merge-next");
  function select(at) {
    changes[index]?.block.classList.remove("current");
    index = at;
    prev.disabled = at === 0;
    next.disabled = at >= changes.length - 1;
    dialog.querySelector(".merge-position").textContent = changes.length ? (at+1) + " / " + changes.length : "0 / 0";
    const current = changes[at];
    if (current) {
      current.block.classList.add("current");
      grid.scrollTop = current.block.offsetTop - 24;
    }
    onSelect(current?.part);
  }
  prev.onclick = () => select(index-1);
  next.onclick = () => select(index+1);
  select(Math.max(0, changes.findIndex(c => c.part.conflict && c.part.value === undefined)));
}

export function renderMerge(dialog, review) {
  const get = selector => dialog.querySelector(selector);
  const options = get(".merge-options");
  const choices = options.querySelectorAll("button");
  const input = get(".merge-input");
  const preview = get(".merge-preview");
  const save = get('[value="merge"]');
  const grid = get(".review-grid");
  let active;

  function update() {
    const count = review.remaining();
    save.disabled = count > 0;
    get(".merge-state").textContent = count ? t("merge.remaining", { count }) : t("merge.ready");
    preview.hidden = count > 0;
    const field = preview.querySelector("textarea");
    const top = field.scrollTop;
    field.value = review.result() ?? "";
    field.scrollTop = top;
    options.hidden = !active?.conflict;
    for (const button of choices) {
      button.setAttribute("aria-pressed", String(active?.choice === button.dataset.choice));
    }
    input.hidden = active?.choice !== "manual";
    grid.querySelector(".current")?.classList.toggle("resolved", active?.value !== undefined);
  }

  for (const button of choices) {
    button.onclick = () => {
      const choice = button.dataset.choice;
      review.resolve(active, choice, active.manual ?? active.mine);
      input.value = active.manual ?? "";
      update();
      if (choice === "manual") input.focus();
    };
  }
  input.oninput = () => {
    review.resolve(active, "manual", input.value);
    update();
  };
  get('[value="cancel"]').onclick = () => dialog.close("cancel");
  save.onclick = () => {
    if (!review.remaining()) dialog.close("merge");
  };
  showChanges(dialog, review.parts, part => {
    active = part;
    input.value = active?.manual ?? "";
    update();
  });
  if (!review.parts.some(p => p.changed)) get(".merge-state").textContent = t("merge.same");
  return () => {
    grid.replaceChildren();
    for (const button of dialog.querySelectorAll("button")) button.onclick = null;
    input.oninput = null;
    input.value = preview.querySelector("textarea").value = "";
  };
}
