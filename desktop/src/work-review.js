import { activateOnEnter, describeButton, fileTool } from "./controls.js";
import { isCurrentAgent } from "./agent-state.js";
import { checkingLink } from "./conversation-save.js";
import { bindMessage, t } from "./i18n.js";

// One row per aligned pair. Separate hunks must never be paired together.
export function sideBySide(lines) {
  const rows = [];
  let removed = [], added = [], old, next;
  function flush() {
    for (let i=0;i<Math.max(removed.length,added.length);i++) {
      rows.push({before:removed[i],after:added[i],first:i===0,changed:true});
    }
    removed=[]; added=[];
  }
  for (const line of lines) {
    if ((old && line.old && line.old !== old+1) || (next && line.new && line.new !== next+1)) {
      flush();
      rows.push({gap:true});
    }
    old = line.old ?? old;
    next = line.new ?? next;
    if (line.old && line.new) {
      flush();
      rows.push({before:line,after:line});
    } else (line.old ? removed : added).push(line);
  }
  flush();
  return rows;
}

function node(tag, text, cls) {
  const el=document.createElement(tag);
  if (text!=null) el.textContent=text;
  if (cls) el.className=cls;
  return el;
}
function button(key, action) {
  const b=node("button");
  bindMessage(b,"review."+key);
  b.onclick=action;
  b.onkeydown=activateOnEnter;
  return b;
}

function reviewResult({pending,error,data,gap}) {
  if (pending) return {state:"loading"};
  if (error) return {state:"failed"};
  if (!data) return {state:"loading"};
  const count=data.files.length;
  const state=data.partial || gap ? "partial" : count ? "ready" : "empty";
  return {state,count};
}

// Rows keep only the identity and display values, never the mutable snapshot.
export function completedReview(workspace,item) {
  const run=workspace.review?.completed(item);
  if (!run) return;
  const {state,count}=reviewResult(run);
  return {key:run.key,state,count};
}

export function renderReviewButton(button,{key,state,count},label) {
  if (!button.classList.contains("agent-review")) {
    button.classList.add("agent-review");
    button.type="button";
    fileTool(button,"diff",label);
    button.append(document.createElement("b"));
    button.onkeydown=activateOnEnter;
  }
  button.dataset.key=String(key);
  button.dataset.result=state;
  button.disabled=state==="loading";
  button.lastChild.textContent=button.disabled ? "…" : state==="failed" ? "!" : String(count);
  const hint=count==null ? t(button.disabled ? "git.loading" : "review.failed") : t("review.inspect",{count});
  describeButton(button,[label,hint,state==="partial" && t("review.partial")].filter(Boolean).join(" · "));
}

export function reviewSummary(run) {
  const result=reviewResult(run);
  if (result.count==null) return result;
  let plus=0, minus=0;
  for (const file of run.data.files) {
    if (!file.diff) continue;
    plus+=file.plus;
    minus+=file.minus;
  }
  return {...result,plus,minus};
}

function lineCounts({plus,minus}) {
  const counts=node("span",null,"review-counts");
  counts.append(node("b","+"+plus,"plus"),node("b","−"+minus,"minus"));
  return counts;
}

export function participation({participants = []}) {
  const details = participants.map(({agent,name,number}) =>
    [agent, name, t("ui.terminal")+" "+number].filter(Boolean).join(" · "));
  if (participants.length === 1) return {label:participants[0].agent,details};
  return {key:participants.length ? "review.shared" : "review.unknown",details};
}

function paintComparison(panel,file,jump,openCurrent,finished,compare) {
  panel.replaceChildren();
  if (!file) return;
  const head=node("div",null,"review-head");
  const location=node("div",null,"review-location");
  const git=node("button");
  git.type="button";
  fileTool(git,"branch",()=>t("review.git",{path:file.path}));
  git.onclick=()=>compare(head,git);
  git.onkeydown=activateOnEnter;
  location.append(node("strong",file.path),git);
  head.append(location);
  panel.append(head);
  const {details}=participation(file);
  if (details.length) {
    const people=node("div",null,"review-people");
    people.append(node("small",t("review.participants")));
    for (const label of details) people.append(node("span",label));
    panel.append(people);
  }
  if (file.status !== "deleted") head.append(button("current", () => openCurrent(file.path)));
  if (!file.diff) {panel.append(node("p",t(file.reason || "review.unavailable")));return;}
  const grid=node("div",null,"review-grid");
  const positions=[];
  let index=-1;
  const navigate = step => {
    index=Math.max(0,Math.min(positions.length-1,index+step));
    if (positions[index]) grid.scrollTop=positions[index].offsetTop;
  };
  const prev=button("prev",()=>navigate(-1)), next=button("next",()=>navigate(1));
  head.append(prev,next);
  const labels=node("div",null,"review-labels");
  labels.append(node("span",t(file.status==="added"?"review.absent":"review.before")),node("span",t(file.status==="deleted"?"review.absent":finished?"review.end":"review.after")));
  panel.append(labels,grid);
  for (const row of sideBySide(file.diff.lines)) {
    if (row.gap) {grid.append(node("div","⋯","review-gap"));continue;}
    const pair=node("div",null,"review-pair");
    if (row.first) positions.push(pair);
    for (const [side,line] of [["old",row.before],["new",row.after]]) {
      const cell=node(line && side==="new" ? "button":"div",null,row.changed && line ? side:"");
      if (line) {
        cell.append(node("small",line[side]),node("span",line.text));
        if (side==="new") cell.onclick=async()=>{
          if (!await jump({path:file.path,number:line.new,text:line.text,base:file.diff.base}) && pair.isConnected) {
            let warning=head.querySelector("em");
            if (!warning) head.append(warning=node("em",t("git.noMatch")));
          }
        };
      }
      pair.append(cell);
    }
    grid.append(pair);
  }
  prev.disabled=next.disabled=!positions.length;
}

export function createWorkReview(workspace, invoke, show, jump, openCurrent, changed=()=>{}, compare) {
  const runs=[], active=new Map();
  // Keep only a key here so eviction releases the snapshot even on a long-lived tab.
  const latest=new WeakMap();
  const chat=agent=>agent.conversation?.id ?? agent.save?.id;
  function completed(item) {
    const link=latest.get(item);
    if (!link || disposed || !item.agentObserved || item.agent!==link.agent ||
        !isCurrentAgent(item) || checkingLink(item.agent) || !workspace.items.includes(item)) return;
    if (link.chat && link.chat!==chat(item.agent)) return;
    return runs.find(r=>r.key===link.key && r.state==="done");
  }
  function invalidate(item) {
    latest.delete(item);
    if (active.has(item)) signal(item,"interrupted");
  }
  function openCompleted(item,key) {
    const run=completed(item);
    if (!run || run.key!==key || run.pending) return;
    run.name=item.name();
    display(run);
  }
  let sequence=0, chosen, tab, disposed=false;
  const manual=Symbol();
  const start=node("button"), open=node("button");
  start.onclick=()=>signal(manual,active.has(manual)?"done":"start");
  open.onclick=()=>display(runs.at(-1));
  fileTool(open,"history",()=>t("review.open"));
  function updateControls() {
    const run=active.get(manual);
    const icon=run?.starting ? "pending" : run ? "finish" : "start";
    start.disabled=!!run?.starting;
    start.setAttribute("aria-busy",String(start.disabled));
    fileTool(start,icon,()=>t("review."+icon));
    open.disabled=!runs.length;
  }
  function render() {
    if (disposed) return;
    updateControls();
    if (!tab || !chosen) return;
    const run=chosen;
    const {panel}=tab;
    const picker=node("select");
    picker.setAttribute("aria-label",t("review.title"));
    for (const r of [...runs].reverse()) {
      const label=[r.time,r.name||t("review.manual"),t("review."+r.state)].join(" · ");
      const option=new Option(label,String(r.key));
      option.selected=r===run;
      picker.add(option);
    }
    picker.onchange=()=>display(runs.find(r=>r.key===Number(picker.value)));
    const header=node("div",null,"review-head");
    header.append(picker,node("strong",run.name || t("review.manual"),"review-name"));
    if (run.state==="active") {
      const refresh=node("button","↻");
      refresh.title=t("editor.files_refresh");
      refresh.disabled=run.pending;
      refresh.onclick=()=>request(run,"read");
      header.append(refresh);
    }
    const summary=reviewSummary(run);
    const info=node("div",null,"review-info");
    info.append(node("span",run.end ? run.time+" → "+run.end : run.time));
    panel.replaceChildren(header,info,node("small",t("review.notice")));
    if (summary.count==null) {
      panel.append(node("p",t(summary.state==="failed"?"review.failed":"git.loading"),"review-"+summary.state));
      return;
    }
    if (summary.state==="partial") panel.append(node("p",t("review.partial"),"review-warning"));
    const {files}=run.data;
    info.append(node("b",t("review.total",summary)),lineCounts(summary));
    if (!files.length) {
      if (summary.state==="empty") panel.append(node("p",t("review.empty")));
      return;
    }
    const list=node("div",null,"review-files");
    const diff=node("div",null,"review-diff");
    panel.append(list,diff);
    const choose = file => {
      run.path=file.path;
      for (const b of list.children) b.setAttribute("aria-pressed",String(b.dataset.path===file.path));
      const current=()=>!disposed && chosen===run && run.path===file.path && workspace.active===tab && diff.isConnected;
      paintComparison(diff,file,line=>jump(line,current),openCurrent,run.state!=="active",
        (head,trigger)=>compare(file.path,head,trigger,()=>current() && trigger.isConnected));
    };
    for (const file of files) {
      const b=node("button");
      const split=file.path.lastIndexOf("/")+1;
      const path=node("span",null,"review-path");
      path.append(node("strong",file.path.slice(split)));
      if (split) path.append(node("small",file.path.slice(0,split)));
      const {key,label}=participation(file);
      path.append(node("span",label ?? t(key),"review-credit"+(key==="review.unknown" ? " unknown" : "")));
      b.append(node("span",t("git."+file.status),"review-kind"),path,
        file.diff ? lineCounts(file) : node("span","—"));
      b.title=file.path;
      b.onkeydown=activateOnEnter;
      b.dataset.path=file.path;
      b.onclick=()=>choose(file);
      list.append(b);
    }
    choose(files.find(f=>f.path===run.path)??files[0]);
  }
  function display(run) {
    if (!run || disposed) return;
    chosen=run;
    if (!tab) {
      const panel=node("section",null,"work-review");
      panel.tabIndex=0;
      tab={kind:"review",panel,name:()=>t("review.title"),focus:()=>panel.focus({preventScroll:true}),
        dispose:()=>{tab=chosen=undefined;}};
    }
    show(tab);
    if (run.state==="active" && !run.pending) request(run,"read");
    else render();
  }
  function request(run,action) {
    const revision=++run.revision;
    if (action==="start") run.starting=true;
    run.pending=true;
    run.chain=run.chain.then(async()=>{
      if (disposed || (action==="read" && revision!==run.revision)) return;
      const data=await invoke("work_interval",{id:workspace.id,key:run.key,action});
      if (revision===run.revision) {run.error=false;run.data=data;}
    }).catch(()=>{
      run.error=true;
    }).finally(()=>{
      if (action==="start") run.starting=false;
      if (revision===run.revision) run.pending=false;
      if (chosen===run) render();
      else if (!disposed) updateControls();
      if (!disposed && action==="finish") changed();
    });
    if (chosen===run) render();
  }
  function signal(source,event) {
    if (disposed) return;
    let run=active.get(source);
    if (event==="start") {
      if (run) return;
      run={key:++sequence,name:source===manual?null:source.name(),time:new Date().toLocaleTimeString(),
        state:"active",chain:Promise.resolve(),revision:0,gap:workspace.recent.unavailable};
      runs.push(run);
      active.set(source,run);
      if (source!==manual && source.agentObserved && isCurrentAgent(source) && source.agent.name==="Codex") {
        latest.set(source,{key:run.key, agent:source.agent, chat:chat(source.agent)});
      }
      request(run,"start");
    } else {
      if (!run) return;
      if (source!==manual && (event!=="done" || !source.agentObserved)) latest.delete(source);
      if (run.pending) run.gap=true;
      active.delete(source);
      run.state=event;
      run.end=new Date().toLocaleTimeString();
      request(run,"finish");
    }
    // Do not replace the comparison someone is reading when a new task starts.
    while (runs.length>8) {
      const stale=runs.findIndex(r=>r!==chosen && r!==run && r.state!=="active");
      if (stale<0) break;
      runs.splice(stale,1);
    }
    if (source===manual && event!=="start") display(run);
    else if (!chosen || chosen===run) render();
    else updateControls();
    if (!disposed) changed();
  }
  render();
  return {controls:[start,open],signal,completed,openCompleted,invalidate,translate:render,
    gap(){for(const r of active.values())r.gap=true;},
    dispose(){disposed=true;active.clear();runs.length=0;}};
}
