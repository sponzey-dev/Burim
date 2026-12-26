import { adjacent, bounds, displayRoot, dropSide, equalize, leaves, merge, minimum, move, owner, reorderTab, toggleZoom } from "./split-layout.js";
import { addActionGroup, createActionMenu, decorateButton } from "./controls.js";
import { bindMessage, bindText, t } from "./i18n.js";
import { bindNewTerminalGesture, bindPaneZoom } from "./tab-strip.js";

// Scroll only the owning surface. A visible tab label can still leave the
// rest of the pane clipped, especially when returning from a wider window.
export function revealPane(element) {
  if (!element?.offsetParent) return;
  const host = element.offsetParent;
  const x = element.offsetLeft, y = element.offsetTop;
  host.scrollLeft = Math.min(x, Math.max(host.scrollLeft, x + element.offsetWidth - host.clientWidth));
  host.scrollTop = Math.min(y, Math.max(host.scrollTop, y + element.offsetHeight - host.clientHeight));
}

// Project each complete pane layout into its own frame. When the window
// shrinks, scrolled panes remain reachable without overlapping a neighbor.
export function adjacentPane(slots, key) {
  const panes = [];
  for (const {workspace} of leaves(displayRoot(slots))) {
    const host = workspace.panel;
    const rect = host.getBoundingClientRect();
    if (!rect.width || !rect.height) continue;
    const sx = rect.width / host.scrollWidth, sy = rect.height / host.scrollHeight;
    for (const pane of leaves(displayRoot(workspace.layout))) {
      const el = workspace.panes.element(pane);
      const left = rect.left + el.offsetLeft * sx, top = rect.top + el.offsetTop * sy;
      panes.push({workspace,pane,left,top,right:left + el.offsetWidth*sx,bottom:top + el.offsetHeight*sy});
    }
  }
  const from = panes.find(p => p.pane === slots.focus?.workspace.layout.focus);
  return from && adjacent(from,panes,key);
}

export function surface(host, tree, width, height, label) {
  const nodes = new Map();
  let boxes = new Map();
  host.classList.add("split-surface");
  const observer = new ResizeObserver(() => {
    arrange();
    revealPane(nodes.get(tree.focus));
  });
  observer.observe(host);

  function arrange() {
    if (!tree.root) {
      boxes.clear();
      return;
    }
    if (!host.clientWidth || !host.clientHeight) return;
    const root = displayRoot(tree);
    const min = minimum(root, width, height);
    boxes = bounds(root, Math.max(host.clientWidth,min.width),
      Math.max(host.clientHeight,min.height),width,height);
    for (const [node, el] of nodes) {
      const box = boxes.get(node);
      if (!box) continue;
      Object.assign(el.style, {left:box.x+"px", top:box.y+"px", width:box.width+"px", height:box.height+"px"});
      if (node.axis) {
        for (const [key, value] of [["min",box.low],["max",box.high],["now",box.offset]]) {
          el.setAttribute("aria-value"+key, Math.round(value / box.space * 100));
        }
      }
    }
  }

  function divider(node) {
    const bar = document.createElement("div");
    bar.className = "split-handle";
    bar.tabIndex = 0;
    bar.setAttribute("role","separator");
    const x = node.axis === "x";
    bar.setAttribute("aria-orientation", x ? "vertical" : "horizontal");
    bindMessage(bar,label,undefined,"aria-label");
    const adjust = offset => {
      const box = boxes.get(node);
      if (!box || box.high <= box.low) return;
      node.ratio = Math.max(box.low,Math.min(offset,box.high)) / box.space;
      arrange();
    };
    let drag;
    const pos = e => x ? e.clientX : e.clientY;
    bar.onpointerdown = e => {
      if (e.button !== 0) return;
      drag = {origin:pos(e), offset:boxes.get(node).offset};
      bar.setPointerCapture(e.pointerId);
      bar.classList.add("dragging");
    };
    bar.onpointermove = e => {
      if (drag) adjust(drag.offset + pos(e) - drag.origin);
    };
    bar.onlostpointercapture = () => {
      drag = null;
      bar.classList.remove("dragging");
    };
    bar.onkeydown = e => {
      const keys = x ? ["ArrowLeft","ArrowRight"] : ["ArrowUp","ArrowDown"];
      if (!keys.includes(e.key)) return;
      e.preventDefault();
      e.stopPropagation();
      adjust(boxes.get(node).offset + (e.key === keys[0] ? -16 : 16));
    };
    return bar;
  }

  function render(leaf) {
    const live = new Set();
    function visit(node) {
      if (!node) return;
      live.add(node);
      const previous = nodes.get(node);
      const el = node.axis ? previous ?? divider(node) : leaf(node,previous);
      // Keep the hidden terminals and editors mounted under their original panes.
      el.hidden = Boolean(tree.zoomed && node !== tree.zoomed);
      if (el !== previous) {
        nodes.set(node,el);
        if (el.parentNode !== host) host.append(el);
      }
      if (node.axis) {
        visit(node.first);
        visit(node.second);
      }
    }
    visit(tree.root);
    for (const [node, el] of nodes) {
      if (live.has(node)) continue;
      nodes.delete(node);
      if (node.axis || !node.workspace) el.remove();
    }
    arrange();
  }
  return {render, arrange, dispose: () => observer.disconnect()};
}

export function directionButtons(prefix, action) {
  return ["right","bottom","left","top"].map(side => {
    const button = document.createElement("button");
    button.dataset.side = side;
    bindMessage(button, prefix+"_"+side);
    button.onclick = () => action(side);
    return button;
  });
}

export function fits(element, side, width, height) {
  return side === "left" || side === "right"
    ? element.clientWidth >= width*2+6 : element.clientHeight >= height*2+6;
}

export function workspaceDropSide(frame, x, y, frameSize) {
  const rect = frame.getBoundingClientRect();
  const u = (x - rect.left) / rect.width;
  const v = (y - rect.top) / rect.height;
  if (!(u >= 0 && u < 1 && v >= 0 && v < 1)) return;
  const side = dropSide(u,v);
  if (side && fits(frame,side,...frameSize)) return side;
}

// The title and all of its agents form a single insertion target.
export function workspaceInsertion(groups, source, y) {
  const from = groups.indexOf(source);
  if (from < 0) return;
  for (const [index, group] of groups.entries()) {
    const {top, height} = group.getBoundingClientRect();
    if (y >= top + height && index < groups.length - 1) continue;
    const before = y < top + height / 2;
    const at = before ? index : index + 1;
    if (at === from || at === from + 1) return;
    return {group, edge: before ? "before" : "after"};
  }
}

const dragDistance = 6;

export function bindWorkspaceDrag(workspace, slots, frameSize, allowed, drop) {
  const {button, group} = workspace;
  const list = group.parentElement;
  let cancel, suppressClick = false;
  // A cancelled drag can still generate a click when released back on its source.
  button.addEventListener("click", event => {
    if (!suppressClick || !event.detail) return;
    event.preventDefault();
    event.stopImmediatePropagation();
  }, true);
  button.onpointerdown = start => {
    if (start.button !== 0 || start.ctrlKey || !start.isPrimary) return;
    suppressClick = false;
    if (cancel || !allowed()) return;
    start.preventDefault();
    const listeners = new AbortController();
    const options = {signal: listeners.signal, capture: true};
    let preview, pointer, animation;
    function hit(event, scroll = false) {
      if (!allowed()) return;
      const {clientX:x, clientY:y} = event;
      const node = document.elementFromPoint(x,y);
      if (list.contains(node)) {
        if (scroll) {
          const {top, bottom} = list.getBoundingClientRect();
          const step = y < top + 18 ? -6 : y > bottom - 18 ? 6 : 0;
          if (step) animation = requestAnimationFrame(() => {
            const previous = list.scrollTop;
            list.scrollTop += step;
            if (previous !== list.scrollTop) render();
          });
        }
        return workspaceInsertion([...list.children], group, y);
      }
      if (slots.zoomed || !workspace.frame.hidden) return;
      const frame = node?.closest(".workspace-frame");
      if (!frame) return;
      const target = leaves(slots.root).find(slot => slot.workspace.frame === frame)?.workspace;
      if (!target) return;
      const side = workspaceDropSide(frame,x,y,frameSize);
      if (side) return {target,side};
    }
    function clear() {
      cancelAnimationFrame(animation);
      if (preview?.group) delete preview.group.dataset.insert;
      if (preview?.target) delete preview.target.frame.dataset.drop;
      preview = undefined;
    }
    function render() {
      if (!pointer) return;
      clear();
      preview = hit(pointer, true);
      if (preview?.group) preview.group.dataset.insert = preview.edge;
      if (preview?.target) preview.target.frame.dataset.drop = preview.side;
    }
    function stop() {
      listeners.abort();
      clear();
      delete button.dataset.dragging;
      cancel = undefined;
    }
    cancel = stop;
    window.addEventListener("pointermove", event => {
      if (event.pointerId !== start.pointerId) return;
      if (!pointer && Math.hypot(event.clientX-start.clientX,event.clientY-start.clientY) < dragDistance) return;
      suppressClick = true;
      button.dataset.dragging = "";
      pointer = event;
      render();
    }, options);
    window.addEventListener("pointerup", event => {
      if (event.pointerId !== start.pointerId) return;
      const dest = preview && hit(event);
      const reorder = dest?.group && dest.group === preview.group && dest.edge === preview.edge;
      const split = dest?.target && dest.target === preview.target && dest.side === preview.side;
      stop();
      if (split) drop(dest.target,dest.side);
      if (reorder) {
        const next = dest.edge === "before" ? dest.group : dest.group.nextElementSibling;
        if (list.moveBefore) list.moveBefore(group, next);
        else {
          const focused = document.activeElement;
          list.insertBefore(group, next);
          if (group.contains(focused)) focused.focus({preventScroll:true});
        }
      }
    }, options);
    window.addEventListener("pointercancel", event => {
      if (event.pointerId === start.pointerId) stop();
    }, options);
    window.addEventListener("keydown", event => {
      if (event.key !== "Escape" || event.isComposing) return;
      event.preventDefault();
      event.stopPropagation();
      suppressClick = true;
      stop();
    }, options);
    window.addEventListener("blur", stop, {signal:listeners.signal});
    window.addEventListener("resize", render, options);
    document.addEventListener("scroll", render, options);
  };
  return () => cancel?.();
}

const paneWidth = 280;
const paneHeight = 170;

// A peer is crossed at its midpoint. Rows stay in place until release.
export function tabInsertion(items, item, x) {
  const from = items.indexOf(item);
  if (from < 0) return;
  let insertion;
  for (const [i,target] of items.entries()) {
    if (i === from || !!target.pinned !== !!item.pinned) continue;
    const {left,width} = target.row.getBoundingClientRect();
    if (x < left + width / 2) {
      if (i < from) return {target,edge:"before"};
      break;
    }
    if (i > from) insertion = {target,edge:"after"};
  }
  return insertion;
}

export function workspacePanes(workspace, {focus, create, selected, setTab, allowed, reopen}) {
  const tree = workspace.layout;
  const view = surface(workspace.panel,tree,paneWidth,paneHeight,"split.resize");
  const elements = new WeakMap();
  const panes = new WeakMap();

  function splitTab(item, pane, side) {
    if (!allowed() || !item || (side && !fits(elements.get(pane),side,paneWidth,paneHeight))) return;
    if (move(tree,item,pane,side)) focus(tree.focus,true);
  }

  function zoom(pane) {
    if (allowed() && toggleZoom(tree,pane)) focus(pane,true);
  }

  function createPane(pane) {
    const box = document.createElement("section");
    box.className = "work-pane";
    elements.set(pane,box);
    panes.set(box,pane);
    box.innerHTML = '<div class="pane-bar"><div class="pane-tabs" role="tablist"></div><div class="pane-gap"></div></div><div class="pane-empty"><button></button></div>';
    const [bar,empty] = box.children;
    const [tabs,gap] = bar.children;
    bindMessage(tabs,"ui.open_items",undefined,"aria-label");
    bindMessage(empty.firstChild,"ui.new_terminal");
    const add = decorateButton(document.createElement("button"),"add",() => t("ui.new_terminal"));
    const menu = createActionMenu("", {icon:"split", name:() => t("split.menu")});
    const directions = directionButtons("split.tab",side => splitTab(pane.active,pane,side));
    const maximize = document.createElement("button");
    maximize.dataset.action = "zoom";
    const restore = decorateButton(document.createElement("button"), "restore", () => t("split.restore_pane"));
    restore.classList.add("restore-pane");
    restore.onclick = maximize.onclick = () => zoom(pane);
    const balance = document.createElement("button");
    balance.dataset.action = "balance";
    bindMessage(balance, "split.balance_panes");
    balance.onclick = () => {
      if (allowed() && equalize(tree)) focus(tree.focus,true);
    };
    const join = document.createElement("button");
    bindMessage(join,"split.merge");
    join.onclick = () => {
      if (allowed() && merge(tree,pane)) focus(tree.focus,true);
    };
    addActionGroup(menu.popover,"",maximize,balance,...directions,join);
    const recent = document.createElement("button");
    bindText(recent, () => t("tabs.reopen") + "  ⌘⇧T");
    recent.setAttribute("aria-keyshortcuts", "Meta+Shift+T");
    recent.onclick = () => reopen(pane);
    if (reopen) addActionGroup(menu.popover, "", recent);
    menu.popover.addEventListener("beforetoggle", e => {
      if (e.newState !== "open") return;
      for (const button of directions) {
        button.disabled = !pane.active || !fits(box,button.dataset.side,paneWidth,paneHeight);
      }
      recent.disabled = !workspace.closedFiles?.available;
      maximize.disabled = !tree.root.axis;
      balance.disabled = !tree.root.axis || Boolean(tree.zoomed);
      bindMessage(maximize, tree.zoomed ? "split.restore_pane" : "split.zoom_pane");
      join.hidden = tree.root === pane;
    });
    bar.append(restore,add,menu.container);
    function choose() {
      if (!selected(pane) && allowed()) focus(pane,false);
    }
    function start() {
      if (!allowed()) return;
      choose();
      void create(workspace);
    }
    add.onclick = empty.firstChild.onclick = start;
    bindNewTerminalGesture(bar,tabs,gap,() => workspace,start);
    box.addEventListener("focusin", choose);
    box.addEventListener("pointerdown",e => {
      if (e.target.closest(".task-tab")) return;
      choose();
    },true);
    tabs.onkeydown = e => {
      const i = pane.items.findIndex(item => item.tab === e.target);
      if (i < 0) return;
      const count = pane.items.length;
      const index = {ArrowLeft:(i+count-1)%count, ArrowRight:(i+1)%count, Home:0, End:count-1}[e.key];
      if (index == null) return;
      e.preventDefault();
      pane.active = pane.items[index];
      focus(pane,false);
      pane.active.tab.focus();
    };
    return box;
  }

  function render() {
    view.render((pane, box = createPane(pane)) => {
      const [bar,empty] = box.children;
      const tabs = bar.firstChild;
      bar.querySelector(".restore-pane").hidden = tree.zoomed !== pane;
      box.toggleAttribute("data-focused",selected(pane));
      empty.hidden = Boolean(pane.active);
      for (const [i,item] of pane.items.entries()) {
        if (tabs.children[i] !== item.row) tabs.insertBefore(item.row,tabs.children[i] ?? null);
        if (item.panel.parentNode !== box) box.append(item.panel);
        setTab(item,item === pane.active);
      }
      return box;
    });
  }

  function bindDrag(item) {
    const tab = item.tab;
    bindPaneZoom(tab, () => zoom(owner(tree,item)));
    bindDrop(tab,item);
  }

  function bindDrop(tab, item, open) {
    tab.onpointerdown = e => {
      if (e.button !== 0 || e.ctrlKey || !allowed()) return;
      if (open) e.preventDefault();
      let preview, marker, scrollFrame, dragging = false;
      const hit = ev => {
        const el = document.elementFromPoint(ev.clientX,ev.clientY);
        const box = el?.closest(".work-pane");
        const pane = panes.get(box);
        if (!pane || !leaves(tree.root).includes(pane)) return;
        if (item && pane.items.includes(item) && el.closest(".pane-tabs, .pane-gap")) {
          return {pane, tabs:item.row.parentElement, insertion:tabInsertion(pane.items,item,ev.clientX)};
        }
        const rect = box.getBoundingClientRect();
        const side = el.closest(".pane-bar") ? undefined :
          dropSide((ev.clientX-rect.left)/rect.width,(ev.clientY-rect.top)/rect.height);
        if (side ? !fits(box,side,paneWidth,paneHeight) : pane.items.includes(item)) return;
        return {box,pane,side};
      };
      function clearPreview() {
        cancelAnimationFrame(scrollFrame);
        if (preview) delete preview.dataset.drop;
        if (marker) delete marker.dataset.insert;
        preview = marker = undefined;
      }
      function previewOrder({tabs,insertion},ev) {
        if (insertion) {
          marker = insertion.target.row;
          marker.dataset.insert = insertion.edge;
        }
        if (tabs.scrollWidth <= tabs.clientWidth) return;
        const {left,right} = tabs.getBoundingClientRect();
        const step = ev.clientX < left+24 ? -8 : ev.clientX > right-24 ? 8 : 0;
        if (!step) return;
        scrollFrame = requestAnimationFrame(() => {
          if (!tab.isConnected || !allowed()) return clearPreview();
          const previous = tabs.scrollLeft;
          tabs.scrollLeft += step;
          if (tabs.scrollLeft !== previous) track(ev);
        });
      }
      function track(ev) {
        if (ev.pointerId !== e.pointerId) return;
        if (!dragging && Math.hypot(ev.clientX-e.clientX,ev.clientY-e.clientY) < dragDistance) return;
        dragging = true;
        clearPreview();
        const dest = hit(ev);
        if (dest?.tabs) return previewOrder(dest,ev);
        preview = dest?.box;
        if (preview) preview.dataset.drop = dest.side ?? "center";
      }
      function finish(ev) {
        if (ev.pointerId != null && ev.pointerId !== e.pointerId) return;
        window.removeEventListener("pointermove",track);
        window.removeEventListener("pointerup",finish);
        window.removeEventListener("pointercancel",finish);
        window.removeEventListener("blur",finish);
        window.removeEventListener("keydown",cancel,true);
        clearPreview();
        if (!dragging) return;
        const suppress = ev => {ev.stopImmediatePropagation(); ev.preventDefault();};
        tab.addEventListener("click",suppress,{capture:true,once:true});
        setTimeout(() => tab.removeEventListener("click",suppress,true),0);
        const dest = ev.type === "pointerup" && hit(ev);
        if (!dest || !allowed()) return;
        if (dest.tabs) {
          if (dest.insertion && reorderTab(dest.pane,item,dest.insertion.target)) {
            render();
            item.row.scrollIntoView({block:"nearest",inline:"nearest"});
          }
          return;
        }
        if (open) open(dest.pane, dest.side, () =>
          tab.isConnected && leaves(tree.root).includes(dest.pane) &&
          (!dest.side || fits(dest.box,dest.side,paneWidth,paneHeight)));
        else splitTab(item,dest.pane,dest.side);
      }
      function cancel(ev) {
        if (ev.key === "Escape") { ev.preventDefault(); ev.stopPropagation(); finish(ev); }
      }
      window.addEventListener("pointermove",track);
      window.addEventListener("pointerup",finish);
      window.addEventListener("pointercancel",finish);
      window.addEventListener("blur",finish);
      window.addEventListener("keydown",cancel,true);
    };
  }
  return {render, bindDrag, bindFile:(button,open) => bindDrop(button,null,open), dispose:view.dispose, element: pane => elements.get(pane)};
}
