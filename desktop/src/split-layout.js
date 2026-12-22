// Branches own geometry only. Leaves hold either a workspace reference or
// ordered references to the existing tabs of one workspace.
function pane() {
  return { items: [], active: undefined };
}

export function layout() {
  const root = pane();
  return { root, focus: root };
}

export function leaves(node) {
  return !node ? [] : node.axis ? [...leaves(node.first), ...leaves(node.second)] : [node];
}

// Zoom changes geometry only. Keep the full tree for ownership and persistence.
export function displayRoot(tree) {
  return tree.zoomed ?? tree.root;
}

export function toggleZoom(tree, pane) {
  if (!tree.root?.axis || !leaves(tree.root).includes(pane)) return false;
  if (tree.zoomed === pane) delete tree.zoomed;
  else tree.zoomed = tree.focus = pane;
  return true;
}

function replace(node, old, next) {
  if (node === old) return next;
  if (node.axis) {
    node.first = replace(node.first, old, next);
    node.second = replace(node.second, old, next);
    if (!node.first || !node.second) return node.first || node.second;
  }
  return node;
}

function split(tree, at, side, next) {
  delete tree.zoomed;
  const before = side === "left" || side === "top";
  const axis = side === "left" || side === "right" ? "x" : "y";
  tree.root = replace(tree.root, at, {
    axis, ratio: 0.5, first: before ? next : at, second: before ? at : next,
  });
}

function neighbor(node, target) {
  if (!node.axis) return;
  if (node.first === target) return leaves(node.second)[0];
  if (node.second === target) return leaves(node.first).at(-1);
  return neighbor(node.first, target) ?? neighbor(node.second, target);
}

export function dismiss(tree, workspace) {
  const slot = leaves(tree.root).find(p => p.workspace === workspace);
  if (!slot) return;
  if (tree.focus === slot) tree.focus = neighbor(tree.root, slot);
  tree.root = replace(tree.root, slot, null);
  if (tree.zoomed === slot || !tree.root?.axis) delete tree.zoomed;
}

export function show(tree, workspace, side, beside) {
  const slots = leaves(tree.root);
  const existing = slots.find(p => p.workspace === workspace);
  // A drop names a specific workspace. Never redirect a stale drop to the focused slot.
  const target = beside ? slots.find(p => p.workspace === beside) : tree.focus;
  if (beside && (!target || existing || tree.zoomed || !["left","right","top","bottom"].includes(side))) {
    return false;
  }
  if (tree.zoomed && tree.zoomed !== existing) delete tree.zoomed;
  if (existing) tree.focus = existing;
  else if (!tree.root) tree.root = tree.focus = {workspace};
  else if (side && target.workspace) {
    const next = {workspace};
    split(tree, target, side, next);
    tree.focus = next;
  } else tree.focus.workspace = workspace;
  return true;
}

export function owner(tree, item) {
  return leaves(tree.root).find(p => p.items.includes(item));
}

// Keep the same objects (including live processes and editor buffers) and
// preserve relative order within both groups.
export function pinsFirst(items) {
  return items.sort((a,b) => Number(!!b.pinned) - Number(!!a.pinned));
}

export function togglePin(tree, item) {
  const pane = owner(tree, item);
  if (!pane) return false;
  item.pinned = !item.pinned;
  pinsFirst(pane.items);
  return true;
}

// Move to the target's original index without closing or activating any tab.
export function reorderTab(pane, item, target) {
  const from = pane.items.indexOf(item);
  const to = pane.items.indexOf(target);
  if (from < 0 || to < 0 || from === to || !!item.pinned !== !!target.pinned) return false;
  pane.items.splice(from,1);
  pane.items.splice(to,0,item);
  return true;
}

export function put(tree, item, destination = tree.focus, activate = true) {
  const previous = owner(tree, item);
  const target = previous ?? destination;
  if (!leaves(tree.root).includes(target)) return false;
  if (!previous) {
    target.items.push(item);
    if (item.pinned) pinsFirst(target.items);
  }
  if (activate || !target.active) target.active = item;
  if (activate) {
    if (tree.zoomed !== target) delete tree.zoomed;
    tree.focus = target;
  }
  return true;
}

export function merge(tree, source) {
  const target = neighbor(tree.root, source);
  if (!target) return false;
  target.items.push(...source.items);
  pinsFirst(target.items);
  if (tree.focus === source) {
    tree.focus = target;
    if (source.active) target.active = source.active;
  }
  tree.root = replace(tree.root, source, null);
  if (tree.zoomed === source || !tree.root.axis) delete tree.zoomed;
  return true;
}

export function remove(tree, item) {
  const source = owner(tree, item);
  if (!source) return false;
  const i = source.items.indexOf(item);
  source.items.splice(i, 1);
  if (source.active === item) source.active = source.items[i] ?? source.items.at(-1);
  if (!source.items.length) merge(tree, source);
  return true;
}

export function move(tree, item, target, side, {fromTree = false} = {}) {
  const source = owner(tree, item);
  if (!source || !leaves(tree.root).includes(target) || (!side && source === target)) return false;
  if (side) {
    if (!["left","right","top","bottom"].includes(side)) return false;
    const next = pane();
    split(tree, target, side, next);
    tree.focus = next;
    if (source === target && source.items.length === 1) {
      // Tab splitting leaves a new empty pane. An explicit file drop names
      // the pane that must contain the file, even when it was the only tab.
      if (!fromTree) return true;
      source.items.pop();
      source.active = undefined;
      return put(tree, item, next);
    }
    target = next;
  }
  remove(tree, item);
  return put(tree, item, target);
}

const grip = 6;

// A change of axis starts a new group. Encode equal spacing in the normal
// preferred ratios so it survives resizing and session restoration.
function spans(node, axis) {
  return node.axis === axis ? spans(node.first,axis) + spans(node.second,axis) : 1;
}

function evenRatio(node) {
  const first = spans(node.first,node.axis);
  return first / (first + spans(node.second,node.axis));
}

export function equalize(tree) {
  if (!tree.root?.axis || tree.zoomed) return false;
  function balance(node) {
    if (!node.axis) return;
    node.ratio = evenRatio(node);
    balance(node.first);
    balance(node.second);
  }
  balance(tree.root);
  return true;
}

export function minimum(node, width, height) {
  if (!node.axis) return {width, height};
  const a = minimum(node.first, width, height);
  const b = minimum(node.second, width, height);
  return node.axis === "x"
    ? {width: a.width + b.width + grip, height: Math.max(a.height,b.height)}
    : {width: Math.max(a.width,b.width), height: a.height + b.height + grip};
}

// Coordinates are local to each surface. Only the displayed size is clamped.
export function bounds(root, width, height, minWidth, minHeight) {
  const result = new Map();
  function place(node, x, y, width, height) {
    if (!node.axis) {
      result.set(node, {x,y,width,height});
      return;
    }
    const horizontal = node.axis === "x";
    const dimension = horizontal ? "width" : "height";
    const space = (horizontal ? width : height) - grip;
    const low = minimum(node.first,minWidth,minHeight)[dimension];
    const high = space - minimum(node.second,minWidth,minHeight)[dimension];
    // For an even group each span takes one divider too, except the last.
    // Other ratios retain the existing drag and saved-layout semantics.
    const preferred = node.ratio === evenRatio(node)
      ? (space + 2 * grip) * node.ratio - grip : space * node.ratio;
    const offset = Math.max(low, Math.min(high, Math.round(preferred)));
    const control = {space,offset,low,high};
    if (horizontal) {
      place(node.first,x,y,offset,height);
      result.set(node,{...control,x:x+offset,y,width:grip,height});
      place(node.second,x+offset+grip,y,space-offset,height);
    } else {
      place(node.first,x,y,width,offset);
      result.set(node,{...control,x,y:y+offset,width,height:grip});
      place(node.second,x,y+offset+grip,width,space-offset);
    }
  }
  place(root,0,0,width,height);
  return result;
}

export function dropSide(x,y) {
  const distances = [x,1-x,y,1-y];
  const near = Math.min(...distances);
  if (near < .25) return ["left","right","top","bottom"][distances.indexOf(near)];
}

// Rectangles come in display order, which also breaks exact ties.
export function adjacent(from, panes, key) {
  const horizontal = key === "ArrowLeft" || key === "ArrowRight";
  const forward = key === "ArrowRight" || key === "ArrowDown";
  const [start,end,low,high] = horizontal
    ? ["left","right","top","bottom"] : ["top","bottom","left","right"];
  let best, distance = Infinity, span = 0, offset = Infinity;
  for (const pane of panes) {
    const gap = forward ? pane[start] - from[end] : from[start] - pane[end];
    const overlap = Math.min(pane[high],from[high]) - Math.max(pane[low],from[low]);
    if (gap < 0 || overlap <= 0) continue;
    const delta = Math.abs(pane[low]+pane[high]-from[low]-from[high]);
    if (gap < distance || (gap === distance &&
        (overlap > span || (overlap === span && delta < offset)))) {
      best = pane;
      distance = gap;
      span = overlap;
      offset = delta;
    }
  }
  return best;
}
