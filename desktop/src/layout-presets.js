import {leaves, pinsFirst} from "./split-layout.js";

// Never derive a temporary identity from an ordinal, path or tab caption.
// Only the same live tab in this view can supply this token again.
const temporary = new WeakMap();
function transient(item) {
  const run = item.terminalId?.(), agent = item.agent;
  const revision = agent?.save?.revision;
  let ref = temporary.get(item);
  if (!ref || ref.run !== run || ref.agent !== agent || ref.revision !== revision) {
    ref = {run,agent,revision,token:crypto.randomUUID()};
    temporary.set(item,ref);
  }
  return {kind:"temporary",token:ref.token};
}

function reference(workspace,item,source) {
  if (item.kind === "editor" || item.kind === "viewer") {
    const target = source.files?.[item.path];
    if (typeof target === "string" &&
        (!item.target || item.target === workspace.path.replace(/\/$/,"")+"/"+target)) {
      return {kind:"file",path:item.path,target};
    }
    return;
  }
  if (item.kind === "terminal") {
    const chat = source.chats?.[item.terminalId()];
    if (chat) {
      // Do not bind an old view to a newer native observation.
      if (item.agent?.conversation?.id && item.agent.conversation.id !== chat.id) return;
      return chat;
    }
    if (item.agent || item.running?.() === false) return;
  }
  return transient(item);
}

function key(ref) {
  switch (ref.kind) {
    case "file": return JSON.stringify(["file",ref.path,ref.target]);
    case "chat": return JSON.stringify(["chat",ref.agent,ref.cwd,ref.id]);
    case "temporary": return JSON.stringify(["temporary",ref.token]);
    default: throw {key:"preset.invalid"};
  }
}

export function guard(workspace) {
  const {layout,items} = workspace;
  const original = [...items];
  const state = () => JSON.stringify([
    layout.root,layout.focus,layout.zoomed,
    items.map(i=>[i.path,i.target,i.pinned,i.terminalId?.(),i.agent?.pid,
      i.agent?.started,i.agent?.save?.revision,i.agent?.conversation?.id])
  ], (name,value) => {
    if (name === "items") return value.map(i=>original.indexOf(i));
    if (name === "active") return original.indexOf(value);
    return value;
  });
  const before = state();
  return () => original.length === items.length && original.every((item,i)=>items[i] === item) &&
    before === state();
}

export function capture(workspace,source) {
  const {layout} = workspace;
  const refs = new Map(), seen = new Set();
  for (const item of workspace.items) {
    const ref = reference(workspace,item,source);
    if (ref) {
      const k = key(ref);
      if (seen.has(k)) throw {key:"preset.ambiguous"};
      seen.add(k);
    }
    // Keep an unmatchable slot for a missing file or unconfirmed agent.
    refs.set(item,ref ?? {kind:"temporary",token:crypto.randomUUID()});
  }
  if (!seen.size) throw {key:"preset.none"};
  function encode(node) {
    if (node.axis) return {kind:"split",axis:node.axis,ratio:node.ratio,
      first:encode(node.first),second:encode(node.second)};
    return {kind:"pane",items:node.items.map(i=>refs.get(i)),
      active:node.items.length ? node.items.indexOf(node.active) : null,focused:node===layout.focus};
  }
  return encode(layout.root);
}

// Produce a detached tree. No old pane, pin or tab changes until commit.
export function arrange(workspace,saved,source) {
  const {layout,items} = workspace;
  const available = new Map(), matched = new Map(), seen = new Set();
  for (const item of items) {
    const ref = reference(workspace,item,source);
    if (!ref) continue;
    const k = key(ref);
    available.set(k,available.has(k) ? null : item);
  }
  const retained = new Map();
  let focused, focusCount=0;
  function decode(node,old) {
    if (node.kind === "split") {
      if (!["x","y"].includes(node.axis) || !(node.ratio>0 && node.ratio<1)) throw {key:"preset.invalid"};
      const same = node.axis === old?.axis;
      const first=decode(node.first,same ? old.first : null);
      const second=decode(node.second,same ? old.second : null);
      if (!first || !second) return first ?? second;
      return {axis:node.axis,ratio:node.ratio,first,second};
    }
    if (node.kind !== "pane" || !Array.isArray(node.items) ||
        (node.items.length ? !Number.isInteger(node.active) || node.active<0 || node.active>=node.items.length
          : node.active !== null)) throw {key:"preset.invalid"};
    if (node.focused) focusCount++;
    const pane = {items:[],active:undefined};
    node.items.forEach((ref,index)=>{
      const k=key(ref);
      if (seen.has(k)) throw {key:"preset.invalid"};
      seen.add(k);
      const item=available.get(k);
      if (!item) return;
      pane.items.push(item);
      matched.set(item,pane);
      if (index===node.active) pane.active=item;
    });
    if (!pane.items.length && node.items.length) return;
    pane.active ??= pane.items[0];
    if (node.focused) focused=pane;
    if (old && !old.axis) retained.set(old,pane);
    return pane;
  }
  const root=decode(saved,layout.root);
  if (focusCount!==1) throw {key:"preset.invalid"};
  if (!root || !matched.size) throw {key:"preset.none"};
  const panes=leaves(root);
  const current=layout.focus.active;
  const focus=matched.get(current) ?? retained.get(layout.focus) ?? focused ?? panes[0];
  for (const previous of leaves(layout.root)) {
    const target=retained.get(previous) ?? focus;
    for (const item of previous.items) {
      if (!matched.has(item)) target.items.push(item);
    }
  }
  if (current) focus.active=current;
  for (const pane of panes) {
    pinsFirst(pane.items);
    pane.active ??= pane.items[0];
  }
  const placed=panes.flatMap(p=>p.items);
  const unique=new Set(placed);
  if (placed.length!==items.length || unique.size!==items.length || items.some(i=>!unique.has(i))) {
    throw {key:"preset.invalid"};
  }
  return {root,focus,counts:{placed:matched.size,skipped:seen.size-matched.size,kept:items.length-matched.size}};
}
