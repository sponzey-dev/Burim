import test from "node:test";
import assert from "node:assert/strict";
import { layout, leaves, show, dismiss, put, move, remove, merge } from "./split-layout.js";

test("only the focused outer slot changes and each workspace retains its own layout", () => {
  const [a,b,c] = ["a/api","b/api","c"].map(path => ({path, layout:layout()}));
  const view = layout();
  show(view,a);
  show(view,b,"right");
  const [left,right] = leaves(view.root);
  const before = structuredClone(b);
  put(a.layout,1); put(a.layout,2); put(a.layout,3);
  move(a.layout,2,a.layout.focus,"right");
  move(a.layout,3,a.layout.focus,"bottom");
  assert.equal(leaves(a.layout.root).length,3);
  const saved = structuredClone(a);
  show(view,a);
  show(view,c);
  assert.equal(left.workspace,c);
  assert.equal(right.workspace,b);
  show(view,b,"bottom");
  assert.equal(view.focus,right);
  show(view,c); show(view,a);
  assert.deepEqual([a,b],[saved,before]);
  show(view,c,"top");
  assert.deepEqual(leaves(view.root).map(p=>p.workspace),[c,a,b]);
  dismiss(view,c);
  assert.equal(view.focus,left);
  dismiss(view,b);
  assert.equal(view.root,left);
});

test("a workspace drop splits the indicated project, keeping its neighbors and inner tabs", () => {
  for (const side of ["left", "right", "top", "bottom"]) {
    const [a,b,c] = ["a/api","b/api","c/api"].map(path => ({path, layout:layout()}));
    const tree = {};
    show(tree,a);
    show(tree,b,"right");
    show(tree,a);
    tree.root.ratio = 0.37;
    const left = tree.focus;
    const terminal = {}, draft = {text:"unsaved"};
    put(b.layout,terminal);
    put(b.layout,draft);
    move(b.layout,draft,b.layout.focus,"right");
    const inner = b.layout.root;
    const active = b.layout.focus;
    put(c.layout,42);
    show(tree,c,side,b);
    assert.equal(tree.root.first,left);
    assert.equal(tree.root.ratio,0.37);
    assert.equal(tree.root.second.axis, ["left","right"].includes(side) ? "x" : "y");
    const before = ["left","top"].includes(side);
    assert.deepEqual(leaves(tree.root).map(slot => slot.workspace),before ? [a,c,b] : [a,b,c]);
    assert.equal(tree.focus.workspace,c);
    assert.equal(b.layout.root,inner);
    assert.equal(b.layout.focus,active);
    assert.equal(b.layout.focus.active,draft);
    assert.equal(inner.first.active,terminal);
    assert.equal(c.layout.focus.active,42);
  }
});

test("invalid workspace drops never fall back to focus, replace a slot or exit zoom", () => {
  const [a,b,c,d] = [{},{},{},{}], tree = {};
  show(tree,a);
  show(tree,b,"right");
  show(tree,a);
  const unchanged = (source,side,target) => {
    const focus = tree.focus;
    const before = leaves(tree.root).map(slot => slot.workspace);
    const zoom = tree.zoomed;
    assert.equal(show(tree,source,side,target),false);
    assert.equal(tree.focus,focus);
    assert.equal(tree.zoomed,zoom);
    assert.equal(leaves(tree.root).length,before.length);
    leaves(tree.root).forEach((slot,i) => assert.equal(slot.workspace,before[i]));
  };
  unchanged(b,"right",a);
  unchanged(c,undefined,b);
  tree.zoomed = tree.focus;
  unchanged(c,"top",a);
  delete tree.zoomed;
  show(tree,d);
  unchanged(c,"top",a);
  dismiss(tree,b);
  unchanged(c,"bottom",b);
});

test("tab moves have one owner, reject stale and cross-workspace destinations, collapse empty panes", () => {
  const a=layout(), b=layout();
  const file={}, shell={};
  const left=a.focus;
  put(a,file); put(a,shell); put(a,file);
  assert.deepEqual(left.items,[file,shell]);
  assert.equal(move(a,file,b.focus,"left"),false);
  assert.equal(move(a,shell,left),false);
  assert.equal(move(b,file,b.focus),false);
  assert.equal(move(a,file,left,"right"),true);
  const right=a.focus;
  assert.equal(left.active,shell);
  assert.equal(right.active,file);
  assert.equal(move(a,file,left),true);
  assert.equal(a.root,left);
  assert.equal(move(a,file,right),false);
  assert.equal(move(a,shell,left,"top"),true);
  assert.ok(merge(a,a.focus));
  assert.equal(a.root,left);
  assert.equal(left.active,shell);
  remove(a,file); remove(a,shell);
  assert.equal(a.root.active,undefined);
  assert.deepEqual(a.root.items,[]);
});

test("splitting a lone tab creates an empty target without cloning its terminal", () => {
  const a=layout(), one=a.focus;
  put(a,1);
  move(a,1,one,"bottom");
  assert.deepEqual(leaves(a.root).map(p=>p.items),[[1],[]]);
  put(a,2);
  remove(a,1);
  assert.equal(a.root.active,2);
  assert.equal(a.focus,a.root);
});

test("resizing clamps to descendant minimums without changing preferred ratios", async () => {
  const { bounds, minimum, dropSide } = await import("./split-layout.js");
  const tree = layout();
  put(tree,1); put(tree,2); put(tree,3);
  move(tree,3,tree.focus,"right");
  move(tree,2,tree.focus,"bottom");
  tree.root.ratio = .8;
  const size = minimum(tree.root, 250, 150);
  assert.deepEqual(size,{width:506,height:306});
  const small=bounds(tree.root,506,306,250,150);
  assert.equal(small.get(tree.root.first).width,250);
  assert.equal(small.get(tree.root.second.first).height,150);
  assert.equal(bounds(tree.root,1006,306,250,150).get(tree.root.first).width,750);
  assert.equal(tree.root.ratio,.8);
  assert.equal(dropSide(.9,.5),"right");
  assert.equal(dropSide(.5,.11),"top");
  assert.equal(dropSide(.5,.5),undefined);
});

test("workspace and pane zoom compose in either order without modifying the split", async () => {
  const { toggleZoom, displayRoot, bounds } = await import("./split-layout.js");
  const a=layout(), b=layout(), outer={};
  show(outer,b); show(outer,a,"left");
  outer.root.ratio=.6;
  for (const [tree, tabs] of [[a,[1,2,3]],[b,[4,5]]]) {
    for (const tab of tabs) put(tree,tab);
    move(tree,tabs[1],tree.focus,"right");
  }
  move(a,3,a.focus,"bottom");
  put(a,1);
  const original=structuredClone(outer.root);
  const rect=width => bounds(displayRoot(outer),width,600,300,205).get(outer.root.second);
  const before=rect(1080);
  for (const [first,second] of [[a,outer],[outer,a]]) {
    toggleZoom(first,first.focus);
    assert.equal(displayRoot(first),first.focus);
    assert.equal(displayRoot(second),second.root);
    if(first===a) assert.deepEqual(rect(1080),before);
    toggleZoom(second,second.focus);
    assert.equal(displayRoot(outer).workspace,a);
    assert.equal(displayRoot(a).active,1);
    toggleZoom(first,first.focus);
    assert.equal(displayRoot(second),second.focus);
    toggleZoom(second,second.focus);
    assert.deepEqual(rect(1080),before);
    assert.deepEqual(outer.root,original);
  }
});

test("zoom follows the live pane only, leaving no stale targets after removal or replacement", async () => {
  const { toggleZoom, displayRoot } = await import("./split-layout.js");
  const tree=layout();
  put(tree,1);
  assert.equal(toggleZoom(tree,tree.focus),false);
  put(tree,2); put(tree,3);
  move(tree,2,tree.focus,"right");
  move(tree,3,tree.focus,"top");
  const pane=tree.focus;
  toggleZoom(tree,pane);
  put(tree,1);
  assert.equal(displayRoot(tree),tree.root);
  toggleZoom(tree,pane);
  remove(tree,3);
  assert.equal(displayRoot(tree),tree.root);
  assert.equal(toggleZoom(tree,pane),false);
  assert.deepEqual(leaves(tree.root).flatMap(p=>p.items),[1,2]);
  const outer={};
  show(outer,"A"); show(outer,"B","right");
  toggleZoom(outer,outer.focus);
  show(outer,"C");
  assert.equal(displayRoot(outer),outer.root);
  toggleZoom(outer,outer.focus);
  dismiss(outer,"C");
  assert.equal(displayRoot(outer).workspace,"A");
});

test("arrows choose a facing pane by distance, overlap, center and display order", async () => {
  const { adjacent } = await import("./split-layout.js");
  const box=(left,top,width,height)=>({left,top,right:left+width,bottom:top+height});
  const a=box(0,0,300,400), b=box(306,0,305,170), c=box(306,176,305,224);
  const distant=box(617,0,300,400), diagonal=box(301,401,300,400);
  const all=[a,b,c,distant,diagonal];
  assert.equal(adjacent(a,all,"ArrowRight"),c);
  assert.equal(adjacent(c,all,"ArrowLeft"),a);
  assert.equal(adjacent(c,all,"ArrowUp"),b);
  assert.equal(adjacent(b,all,"ArrowDown"),c);
  assert.equal(adjacent(a,all,"ArrowLeft"),undefined);
  assert.equal(adjacent(a,[a,diagonal],"ArrowRight"),undefined);
  const d=box(306,100,100,100),e=box(306,0,100,100),f=box(306,200,100,100);
  assert.equal(adjacent(a,[a,e,d,f],"ArrowRight"),d);
});

test("equalization accounts for every divider and preserves the other axis and live tabs", async () => {
  const { equalize, bounds, minimum, toggleZoom } = await import("./split-layout.js");
  for (const axis of ["x","y"]) {
    const tree=layout();
    [1,2,3,4].forEach(item=>put(tree,item));
    const side=axis==="x"?"right":"bottom";
    move(tree,2,tree.focus,side);
    move(tree,3,tree.focus,side);
    move(tree,4,tree.focus,axis==="x"?"top":"left");
    const {root,focus}=tree;
    root.ratio=.43;
    root.second.second.ratio=.62;
    const order=leaves(root);
    toggleZoom(tree,focus);
    assert.equal(equalize(tree),false);
    assert.equal(root.ratio,.43);
    toggleZoom(tree,focus);
    assert.ok(equalize(tree));
    const saved=structuredClone(root);
    const dimension=axis==="x"?"width":"height";
    const min=minimum(root,280,170);
    for (const size of [1200,1201,1202,1623,min[dimension],1462]) {
      const boxes=bounds(root,size,size,280,170);
      const widths=order.map(p=>boxes.get(p)[dimension]);
      assert.ok(Math.max(...widths)-Math.min(...widths)<=1, widths.join(","));
      assert.equal(widths[0]+widths[1]+widths[2]+12,size);
    }
    assert.equal(root.second.second.ratio,.5);
    equalize(tree);
    assert.deepEqual(root,saved);
    assert.equal(tree.focus,focus);
    assert.ok(leaves(root).every((p,i)=>order[i]===p));
  }
  assert.equal(equalize(layout()),false);
});

test("a tree drop sends the only tab to the requested edge", () => {
  const tree = layout(), file = {};
  put(tree,file);
  move(tree,file,tree.focus,"right",{fromTree:true});
  assert.deepEqual(leaves(tree.root).map(p=>p.items),[[],[file]]);
  assert.equal(tree.focus.active,file);
});

test("pins stay with the actual tab across moves and merges, without changing selection", async () => {
  const { togglePin } = await import("./split-layout.js");
  const tree = layout(), left = tree.focus;
  const [a,b,c,d] = ["a","b","c","d"].map(name => ({name}));
  for (const item of [a,b,c,d]) put(tree,item);
  togglePin(tree,c);
  togglePin(tree,b);
  assert.deepEqual(left.items,[c,b,a,d]);
  assert.equal(left.active,d);
  move(tree,d,left,"right");
  const right = tree.focus;
  move(tree,b,right);
  assert.deepEqual(right.items,[b,d]);
  merge(tree,right);
  assert.deepEqual(left.items,[c,b,a,d]);
  assert.equal(left.active,b);
  togglePin(tree,c);
  assert.deepEqual(left.items,[b,c,a,d]);
  assert.equal(togglePin(layout(),b),false);
  assert.equal(b.pinned,true);
});
