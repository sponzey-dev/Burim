import {arrange,capture,guard} from "./layout-presets.js";
import {activateOnEnter,decorateButton} from "./controls.js";
import {profileName,renderMessage,t} from "./i18n.js";
import {leaves} from "./split-layout.js";

function el(tag,text) {
  const node=document.createElement(tag);
  if (text!==undefined) node.textContent=text;
  return node;
}
function button(text,action) {
  const node=el("button",text);
  node.type="button";
  node.onclick=action;
  node.onkeydown=activateOnEnter;
  return node;
}
function diagram(node) {
  const span=el("span");
  if (node.kind==="split") {
    span.style.flexDirection=node.axis==="x"?"row":"column";
    const first=diagram(node.first),second=diagram(node.second);
    first.style.flexGrow=node.ratio;
    second.style.flexGrow=1-node.ratio;
    span.append(first,second);
  }
  return span;
}

export function openPresets(workspace,invoke,valid,restoreFocus) {
  const dialog=el("dialog");
  dialog.className="layout-presets";
  const title=t("preset.title");
  dialog.setAttribute("aria-label",title);
  const head=el("header"),scope=el("p",workspace.path),body=el("div"),status=el("p");
  const close=decorateButton(button("",()=>dialog.close()),"close",()=>t("batch.close"));
  head.append(el("h2",title),close);
  scope.className="preset-scope";
  status.setAttribute("role","status");
  dialog.append(head,scope,body,status);
  document.body.append(dialog);
  let catalog,busy=false,writing=false,back;
  dialog.onclose=()=>{dialog.remove();restoreFocus();};
  dialog.oncancel=event=>{
    if (writing) return event.preventDefault();
    // Esc during asynchronous resolution must also cancel the pending save.
    if (!busy && back) {
      event.preventDefault();
      back();
    }
  };
  dialog.showModal();

  async function run(action) {
    if (busy) return;
    busy=true;
    status.textContent="";
    body.inert=true;
    try {await action();}
    catch (error) {
      status.textContent=renderMessage(error);
    } finally {
      writing=busy=body.inert=false;
      close.disabled=false;
    }
  }
  async function request(change,paths=[]) {
    if (!dialog.open || !valid()) throw {key:"preset.stale"};
    if (change) writing=close.disabled=true;
    const response=await invoke("layout_presets",{id:workspace.id,expected:catalog?.stamp,change,paths});
    if (!valid() || !dialog.open) throw {key:"preset.stale"};
    return response;
  }
  async function resolve() {
    const current=guard(workspace);
    const paths=workspace.items.filter(i=>i.kind==="editor"||i.kind==="viewer").map(i=>i.path);
    const result=await request(undefined,paths);
    if (!current()) throw {key:"preset.stale"};
    return result;
  }
  function show(...nodes) {
    status.textContent="";
    body.replaceChildren(...nodes);
    requestAnimationFrame(()=>{ if (dialog.open && !busy) body.querySelector("input,button")?.focus(); });
  }
  function list() {
    back=null;
    const rows=el("div");
    rows.className="preset-rows";
    for (const [name,tree] of Object.entries(catalog.layouts)) {
      const row=el("div");
      const apply=button("",()=>run(async()=>{
        const source=await resolve();
        const {root,focus,counts}=arrange(workspace,source.layouts[name],source);
        const tree=workspace.layout;
        const zoomed=Boolean(tree.zoomed);
        Object.assign(tree,{root,focus});
        if (zoomed && root.axis) tree.zoomed=focus;
        else delete tree.zoomed;
        workspace.panes.render();
        for (const pane of leaves(root)) pane.active?.resize?.();
        dialog.close();
        if (counts.skipped || counts.kept) {
          const note=el("div",t("preset.result",{...counts,project:workspace.name}));
          note.className="preset-result";
          note.setAttribute("role","status");
          document.querySelector(".preset-result")?.remove();
          document.body.append(note);
          setTimeout(()=>note.remove(),5000);
        }
      }));
      apply.className="preset-apply";
      const mini=diagram(tree);
      mini.className="preset-mini";
      mini.setAttribute("aria-hidden","true");
      apply.append(mini,el("strong",name));
      const remove=decorateButton(button("",()=>confirm(name,true)),"close",()=>t("preset.remove",{name}));
      row.append(apply,remove);
      rows.append(row);
    }
    const save=button(t("preset.save"),edit);
    save.className="preset-new";
    save.disabled=!workspace.items.length;
    show(rows,save);
  }
  function edit() {
    back=list;
    const input=el("input");
    input.placeholder=t("preset.name");
    input.setAttribute("aria-label",input.placeholder);
    const save=button(t("ui.save"),()=>{
      const name=input.value.trim();
      if (!name) return;
      if (Object.hasOwn(catalog.layouts,name)) confirm(name,false);
      else write(name,false);
    });
    save.disabled=true;
    input.oninput=()=>{save.disabled=!input.value.trim();};
    input.onkeydown=event=>{
      if (event.key==="Enter"&&!event.isComposing&&event.keyCode!==229) {
        event.preventDefault();
        if (!event.repeat) save.click();
      }
    };
    show(input,actions(save));
  }
  function actions(ok) {
    const buttons=el("div");
    buttons.className="dialog-buttons";
    buttons.append(button(t("ui.cancel"),list),ok);
    return buttons;
  }
  function confirm(name,remove) {
    back=list;
    const ok=button(t(remove?"ui.remove":"preset.replace"),()=>write(name,remove));
    show(el("p",t(remove?"preset.confirm_remove":"preset.confirm_replace",{name})),actions(ok));
  }
  function write(name,remove) {
    run(async()=>{
      const layout=remove?null:capture(workspace,await resolve());
      catalog=await request({name,layout});
      list();
    });
  }
  run(async()=>{
    catalog=await request();
    scope.textContent=profileName(catalog.stamp.profile)+" · "+workspace.path;
    list();
  });
}
