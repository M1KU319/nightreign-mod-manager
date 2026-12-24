
'use strict';
// This preview never reads a game installation, save files, credentials or the network.
const $ = (selector, root=document) => root.querySelector(selector);
const $$ = (selector, root=document) => [...root.querySelectorAll(selector)];
const main = $('#content');
const dialog = $('#dialog');
// Key presses, including Escape and native button activation, bypass motion.
const setInput=mode=>{
  const root=document.documentElement;
  if(root.dataset.input!==mode)root.dataset.input=mode;
};
document.addEventListener('pointerdown',()=>setInput('pointer'),true);
document.addEventListener('keydown',()=>setInput('keyboard'),true);
const fineHover=window.matchMedia?.('(hover: hover) and (pointer: fine)');
const esc = value => String(value ?? '').replace(/[&<>"']/g, c => ({
  '&':'&amp;', '<':'&lt;', '>':'&gt;', '"':'&quot;', "'":'&#39;'
})[c]);
const number = value => value == null ? '未记录' : value.toLocaleString('en-US');
const role = i => i===0 ? '自己' : '队友 '+i;
const metrics = {out:'输出',in:'承伤'};
const outcome = {win:'胜利',loss:'失败',quit:'退出'};
const tones = {win:'green',loss:'red',quit:'quiet'};
const pages = {home:['首页','home'],mods:['模组','cube'],share:['分享与安装','exchange'],saves:['存档','save'],history:['战绩','trophy']};
const palette = ['#dec48d','#89b7f6','#79c6ba','#be9beb','#ef9591','#c9da78'];
const mods = {
  co:{name:'无缝联机', icon:'swords', shade:'blue', desc:'和 Steam 好友一起游玩',version:'1.2'},
  stats:{name:'伤害统计',icon:'pulse',shade:'amber',desc:'结算时查看全队输出和承伤',version:'2.0'},
  map:{name:'地图标记',icon:'compass',shade:'jade',desc:'在地图上标出重要地点',version:'1.3'},
  view:{name:'视野调整',icon:'eye',shade:'violet',desc:'调整镜头距离与视野范围',version:'1.1'},
  light:{name:'轻量界面',icon:'feather',shade:'slate',desc:'探索时隐藏次要提示',version:'1.0'}
};
const modIds=Object.keys(mods);
// Available through the installation example, outside the five initial local mods.
mods.map2={...mods.map,version:'1.4'};
mods.glow={name:'掉落物发光',icon:'eye',shade:'violet',desc:'让掉落物更容易看见',version:'1.4'};
const makePlayers = (out, taken, heroes=['追踪者','铁眼','守护者','女爵','无赖','隐士']) =>
  out.map((value,i)=>({name:role(i),hero:heroes[i],out:value,in:taken[i]??null}));
const makeMatch = (id,target,result,date,minutes,players)=>({id,target,result,date,seconds:minutes*60,players});
function initialState(){
  return {
    packId:'friends', exchange:{tab:'send',code:'',draft:'',received:false},
    packs:[
      {id:'friends',name:'好友联机',icon:'team',saveId:'friends',enabled:['co','stats','map'],order:[...modIds]},
      {id:'solo',name:'单人探索',icon:'compass',saveId:'solo',enabled:['stats','map','view'],order:['map','stats','view','light','co']},
      {id:'challenge',name:'进阶挑战',icon:'flag',saveId:null,enabled:['stats','light'],order:['stats','view','light','map','co']}
    ],
    saves:[
      {id:'friends',name:'联机专用',file:'NRPABCDEF-01.sl2',time:'今天  20:15',backups:['昨天  19:10']},
      {id:'solo',name:'单人专用',file:'NRPABCDEF-02.sl2',time:'昨天  18:27',backups:[]}
    ],
    history:[
      makeMatch(1,'三头犬','win','今天 20:15',30,makePlayers([36000,24000,12000],[2400,1500,2100])),
      makeMatch(2,'黑夜之王','loss','昨天 22:32',27,makePlayers([21800,28900,17000],[4500,2700,3900],['铁眼','追踪者','女爵'])),
      makeMatch(3,'智慧之虫','win','昨天 19:50',32,makePlayers([38000],[2850],['守护者'])),
      makeMatch(4,'黑夜之王','win','12 月 20 日 21:12',34,makePlayers([42000,37000,26700],[1900,3000,2400],['女爵','铁眼','无赖'])),
      makeMatch(5,'三头犬','quit','12 月 19 日 18:31',11,makePlayers([9300,6200],[1200,null])),
      makeMatch(6,'六人远征','win','12 月 18 日 20:26',31,makePlayers([36000,24000,12000,16000,8000,4000],[2400,1500,2100,500,1500,2000])),
      makeMatch(7,'兆象','loss','12 月 18 日 18:20',23,makePlayers([16400,20300,11600],[2400,3700,3100])),
    ],
    logs:[['今天  19:45','好友联机','联机专用'],['昨天  18:00','单人探索','单人专用']],
    modFilter:'all', matchFilter:'all', metric:'out', saveNext:3, matchNext:8
  };
}
let state=initialState();
const sample=initialState().history[0];
const pack=()=>state.packs.find(p=>p.id===state.packId);
const save=()=>state.saves.find(s=>s.id===pack().saveId);
const stamp=()=> '今天 '+new Date().toLocaleTimeString('zh-CN',{hour:'2-digit',minute:'2-digit',hour12:false});
function elapsed(seconds){
  if(seconds==null) return '时长未知';
  const extra=seconds%60;
  return Math.floor(seconds/60)+' 分钟'+(extra?' '+extra+' 秒':'');
}
function summary(players,key){
  const values=players.map(p=>p[key]);
  const missing=values.filter(n=>n==null).length;
  const sum=values.reduce((t,x)=>t+(x??0),0);
  if(missing||!sum) return {sum,missing,shares:[],reason:missing?(missing===players.length?'未记录':'数据不全'):'合计为 0'};
  // 与宿主 summarize_damage 一致，用最大余数法让显示的占比之和等于 100%。
  const shares=values.map(v=>Math.floor(v*1000/sum));
  const rest=1000-shares.reduce((t,x)=>t+x,0);
  values.map((v,i)=>({i,r:v*1000%sum})).sort((a,b)=>b.r-a.r).slice(0,rest).forEach(({i})=>shares[i]++);
  return {sum,missing,shares,reason:''};
}
const pct=n=>n==null?'—':(n/10).toFixed(n%10?1:0)+'%';
const mark=i=>`<span class="member-key" style="--ink:${palette[i]}" aria-hidden="true"></span>`;
const status=result=>`<span class="result ${tones[result]}">${outcome[result]}</span>`;
function arcs(values,colors=palette,interactive=false){
  const total=values.reduce((a,b)=>a+b,0);
  let start=0;
  const point=v=>{
    const rad=v*2*Math.PI/total;
    return `${(60+49*Math.sin(rad)).toFixed(4)} ${(60-49*Math.cos(rad)).toFixed(4)}`;
  };
  return values.map((v,i)=>{
    if(!v||!total) return '';
    const d=v===total?'M 60 11 A 49 49 0 0 1 60 109 A 49 49 0 0 1 60 11 Z':
      `M ${point(start)} A 49 49 0 ${v>total/2?1:0} 1 ${point(start+v)}`;
    start+=v;
    const path=`d="${d}" stroke="${colors[i]}"`;
    if(!interactive)return `<path ${path}/>`;
    // Keep the hit area constant. Only the selected rim changes opacity.
    return `<path ${path} stroke-width="12" opacity=".8" pointer-events="none"/>
      <path ${path} stroke-width="18" data-member="${i}" data-action="member"/>`;
  }).join('');
}
function ring(values,top,bottom,{colors=palette,interactive=false,extra=''}={}){
  return `<div class="ring ${values.some(Boolean)?'':'empty'} ${extra}">
    <svg viewBox="0 0 120 120" aria-hidden="true" fill="none" stroke-width="13">
      <circle cx="60" cy="60" r="49" stroke="#2a3544"/>
      ${arcs(values,colors,interactive)}
    </svg>
    <div class="ring-text"><strong>${top}</strong><span>${bottom}</span></div>
  </div>`;
}
function btn(action,label,style='outline',picture='',attrs=''){
  return `<button type="button" class="btn ${style}" data-action="${action}" ${attrs}>${picture?icon(picture,18):''}${label}</button>`;
}
function textButton(action,label,attrs=''){
  return `<button class="text-button" data-action="${action}" ${attrs}>${label}${icon('right',15)}</button>`;
}
function iconButton(action,picture,title,attrs=''){
  return `<button type="button" class="icon-button" aria-label="${esc(title)}" title="${esc(title)}" data-action="${action}" ${attrs}>${icon(picture,18)}</button>`;
}
function hint(text,logo='info'){return `<p class="explain">${icon(logo,17)}<span>${text}</span></p>`;}
// The ink and the selected label share one moving mask, including the 3px gaps.
function tabMask(index,count){
  const side=n=>`calc((100% + 3px) * ${n} / ${count})`;
  return `inset(0 ${side(count-index-1)} 0 ${side(index)} round 4px)`;
}
function tabs(action,labels,selected,title){
  const ids=Object.keys(labels);
  return `<div class="segments" role="group" aria-label="${title}" style="--choices:${ids.length}">
    ${ids.map(id=>`<button data-action="${action}" data-id="${id}" aria-pressed="${selected===id}">${labels[id]}</button>`).join('')}
    <span class="selection" aria-hidden="true" style="clip-path:${tabMask(ids.indexOf(selected),ids.length)}">
      ${ids.map(id=>`<span>${labels[id]}</span>`).join('')}
    </span></div>`;
}
function selectTab(el){
  const group=el.closest('.segments');
  const buttons=$$('button',group);
  buttons.forEach(b=>b.setAttribute('aria-pressed',String(b===el)));
  $('.selection',group).style.clipPath=tabMask(buttons.indexOf(el),buttons.length);
}
function header(title,tools='',sub=''){
  return `<div class="section-title"><div><h1>${title}</h1>${sub?`<p>${sub}</p>`:''}</div><div class="actions">${tools}</div></div>`;
}
function modBadge(id){
  const m=mods[id];return `<span class="mod-icon ${m.shade}">${icon(m.icon,26)}</span>`;
}
function modRow(id,detailed=false){
  const m=mods[id],active=pack().enabled.includes(id),pos=pack().order.indexOf(id);
  const dimmed=detailed&&!active?'disabled-mod':'';
  return `<li class="mod-row ${dimmed}">
    ${detailed?`<span class="order">${(pos+1).toString().padStart(2,'0')}</span>`:''}
    ${modBadge(id)}
    <span class="mod-label"><b>${m.name}${detailed?`<small>v${m.version}</small>`:''}</b><small>${m.desc}</small></span>
    ${detailed?`<div class="row-controls">
      ${iconButton('move','up','上移'+m.name,`data-id="${id}" data-step="-1" ${pos===0?'disabled':''}`)}
      ${iconButton('move','down','下移'+m.name,`data-id="${id}" data-step="1" ${pos+1===pack().order.length?'disabled':''}`)}
    </div>`:''}
    <button type="button" class="switch" role="switch" aria-checked="${active}" aria-label="${m.name}" data-action="toggle" data-id="${id}"><span></span></button>
  </li>`;
}
function configurator(){
  const s=save();
  return `<div class="config">
    <button class="picker" data-action="packs">${icon('layers',25)}<span><small>当前整合包</small><b>${pack().name}${icon('down',16)}</b></span></button>
    <button class="picker" data-action="saves">${icon('save',24)}<span><small>游戏存档</small><b class="${s?'':'amber-text'}">${s?esc(s.name):'请选择存档'}${icon('down',16)}</b></span></button>
    <button class="picker save-ok" data-route="saves">${icon('shield',25)}<span><small>已识别 Steam 存档</small><b>原版存档受保护</b></span>${icon('right',16)}</button>
  </div>`;
}
function lastGame(){
  const m=state.history[0];
  if(!m)return `<div class="empty-state">${icon('trophy',34)}<p>还没有战绩</p>${btn('record','记录一局','outline','plus')}</div>`;
  return `<div class="recent-body">
    <div class="recent-meta"><b>${status(m.result)}${esc(m.target)}</b>
      <span class="duration">${icon('clock',15)}${elapsed(m.seconds)}</span>
      ${tabs('metric',metrics,state.metric,'显示伤害类型')}
    </div>
    <div class="metric-values">${recentValues(m)}</div>
  </div>`;
}
function recentValues(m){
  const key=state.metric,stats=summary(m.players,key);
  const center=stats.missing===m.players.length?'—':stats.sum<1000000?number(stats.sum):
    stats.sum.toLocaleString('zh-CN',{notation:'compact',maximumFractionDigits:1});
  const label=(stats.missing?'已知':'全队')+metrics[key];
  return `<div class="donut-and-list ${m.players.length>4?'many':''}">
      <button class="donut-link" data-action="report" data-id="${m.id}" aria-label="查看${esc(m.target)}完整结算，${label} ${stats.missing===m.players.length?'未记录':number(stats.sum)}">
        ${ring(stats.shares,center,label)}
      </button>
      <div class="legend" aria-label="${metrics[key]}明细">
        ${m.players.map((p,i)=>`<button data-action="report" data-id="${m.id}" data-member="${i}" title="查看${esc(p.name)}的结算明细">
          ${mark(i)}<span>${esc(p.name)}</span><b>${number(p[key])}</b><span>${pct(stats.shares[i])}</span>
        </button>`).join('')}
      </div>
    </div>
    ${stats.reason?`<small class="missing-note">${metrics[key]}${stats.reason}，本局不计算该项占比。</small>`:''}`;
}
function home(){
  const ready=!!save();
  const latest=state.history[0];
  return `<section class="hero">
    <div class="scene">
      <div class="eyebrow" lang="en"><span></span>ELDEN RING<span></span></div>
      <h1 lang="en">NIGHTREIGN</h1>
      <div class="launch-status">
        <button data-action="checks" class="${ready?'mint':'amber-text'}">${icon(ready?'ready':'alert',17)}${ready?'准备就绪':'未选存档'}${icon('right',13)}</button>
        <span>离线模式，不连接官方服务器</span>
      </div>
      <div class="launch-tools">
        <button class="launch" data-action="${ready?'launch':'saves'}">${icon(ready?'play':'folder',23)}${ready?'启动游戏':'选择存档'}</button>
        <button class="hero-link" data-action="share" aria-label="分享模组">${icon('share',18)}<span>分享<span>模组</span></span></button>
        <button class="hero-link" data-action="install" aria-label="安装模组">${icon('install',18)}<span>安装<span>模组</span></span></button>
      </div>
    </div>${configurator()}
  </section>
  <div class="overview">
    <section class="panel mod-panel">
      <header><h2>常用模组</h2>${textButton('toMods','管理模组')}</header>
      <ul class="quick-mods">${pack().order.slice(0,3).map(id=>modRow(id)).join('')}</ul>
    </section>
    <section class="panel last-panel">
      <header><h2>最近一局</h2>${latest?textButton('report','查看结算',`data-id="${latest.id}"`):textButton('toHistory','全部战绩')}</header>
      <div id="last-game">${lastGame()}</div>
    </section>
  </div>`;
}


function modResults(){
  const rows=pack().order.filter(id=>state.modFilter==='all'||pack().enabled.includes(id)===(state.modFilter==='on'));
  return rows.length?`<ul class="mod-list">${rows.map(id=>modRow(id,true)).join('')}</ul>`:
    `<div class="empty-state"><p>没有符合条件的模组。</p>${btn('modFilter','查看全部','outline','','data-id="all"')}</div>`;
}
const modCount=()=>`${pack().enabled.length} / ${pack().order.length} 个已启用`;
function modPage(){
  return `${header('模组管理',btn('share','分享模组','outline','share')+btn('install','安装模组','outline','install')+btn('packs','切换整合包','primary','layers'),'选择本次游玩的模组，改动只影响当前整合包。')}
    <section class="panel wide-panel">
      <header><h2>${pack().name}<small id="mod-count">${modCount()}</small></h2>
        ${tabs('modFilter',{all:'全部',on:'已启用',off:'已关闭'},state.modFilter,'筛选模组')}
      </header>
      <div id="mod-results">${modResults()}</div>
    </section>
    <div class="page-last">${hint('模组从上到下依次加载。用上下箭头调整顺序。','layers')}${btn('home','返回首页','outline','home')}</div>`;
}
function savePage(){
  const active=save(), vanilla={id:'vanilla',name:'原版存档',file:'NR0000.sl2',time:'12 月 17 日 20:30',backups:[]};
  return `${header('游戏存档',btn('create','新建副本','primary','plus'),'使用独立副本玩模组，保留原版游戏进度。')}
    <section class="detected">
      <div class="slot"><span class="save-icon original">${icon('shield',25)}</span><div>
        <b>已自动识别 Steam 存档</b><small>演示账号 · 尾号 0000</small>
      </div></div>
      <div class="actions">${btn('scan','重新扫描','plain','refresh')}${btn('path','查看位置','outline','folder')}</div>
    </section>
    <section class="panel wide-panel">
      <header><h2>我的存档</h2><button class="text-button" data-action="packs">当前整合包 · ${pack().name}${icon('down',16)}</button></header>
      <ul class="save-list">${[...state.saves,vanilla].map(s=>{
        const isCurrent=active?.id===s.id, original=s===vanilla;
        return `<li class="save-row">
          <span class="save-icon ${original?'original':''}">${icon(original?'lock':'save',23)}</span>
          <span class="save-info"><b>${esc(s.name)} ${isCurrent?'<span class="result green">使用中</span>':original?'<span class="result quiet">只读</span>':''}</b><small>${s.file}</small></span>
          <span class="date"><small>上次更新</small>${s.time}</span>
          <div class="actions">${original?btn('create','创建副本','outline','copy'):
             btn('backup','备份','plain','',`data-id="${s.id}"`)+
             (s.backups.length?btn('backups','还原','plain','',`data-id="${s.id}"`):'')+
             (isCurrent?btn('saves','切换','outline','',''):btn('useSave','使用','outline','',`data-id="${s.id}"`))}</div>
        </li>`;
      }).join('')}</ul>
    </section>
    <div class="page-last">${hint('原版存档只能作为副本的来源。备份和还原只会影响所选副本。','lock')}${btn('home','返回首页','outline','home')}</div>`;
}
function overviewStats(){
  const list=state.history;
  const [wins,losses,quits]=Object.keys(outcome).map(r=>list.filter(m=>m.result===r).length);
  const rate=(wins+losses)?(wins/(wins+losses)*100).toFixed(1).replace(/\.0$/,'')+'%':'—';
  const average=(key)=>{
    const values=list.map(m=>m.players[0][key]).filter(n=>n!=null);
    const total=values.reduce((s,v)=>s+v,0);
    return `<div class="stat"><span>我的场均${metrics[key]}</span><strong>${values.length?number(Math.round(total/values.length)):'—'}</strong>
      <small>${values.length?'累计 '+number(total):'暂无数据'}</small></div>`;
  };
  return `<section class="all-stats">
    <div class="stat record-graph">
      ${ring([wins,losses,quits],list.length,'总场次',{colors:['#70c5ac','#de9286','#8090a9']})}
      <div><span class="mint">${wins} 胜</span><span class="red">${losses} 负</span><span>${quits} 退出</span></div>
    </div>
    <div class="stat"><span>胜率</span><strong>${rate}</strong><small>退出不计入胜率</small></div>
    ${average('out')}${average('in')}
  </section>`;
}
const queryFilter={query:''};
function historyRows(){
  const key=queryFilter.query.trim().toLowerCase();
  const items=state.history.filter(m=>{
    return (state.matchFilter==='all'||m.result===state.matchFilter) &&
      [m.target,...m.players.flatMap(p=>[p.name,p.hero])].some(v=>v.toLowerCase().includes(key));
  });
  return items.length?items.map(m=>`<li><button class="history-row" data-action="report" data-id="${m.id}">
    ${status(m.result)}
    <span class="cell"><b>${esc(m.target)}</b><small>${esc(m.players[0].hero||m.players[0].name)} · ${m.players.length} 人</small></span>
    <span class="cell date"><span>${m.date}</span><small>${elapsed(m.seconds)}</small></span>
    <span class="cell stat-cell"><small>我的输出</small><b>${number(m.players[0].out)}</b></span>
    <span class="cell stat-cell"><small>我的承伤</small><b>${number(m.players[0].in)}</b></span>
    <span class="more-read"><span>查看结算</span>${icon('right',16)}</span>
  </button></li>`).join(''):`<li class="empty-state">${icon('trophy',36)}${state.history.length?'没有找到相符的对局。':'还没有战绩，先记一局吧。'}
    ${state.history.length?btn('clearFilters','清除筛选'):btn('record','记录一局','outline','plus')}</li>`;
}
function historyPage(){
  return `${header('历史战绩',btn('source','战绩来源','plain','info')+btn('record','记录一局','primary','plus'),'统计已记录的对局。点开任意一局，查看全队输出和承伤。')}
  ${overviewStats()}
  <section class="panel wide-panel">
    <header>${tabs('matchFilter',{all:'全部',win:'胜利',loss:'失败',quit:'退出'},state.matchFilter,'筛选结果')}
      <label class="search">${icon('search',17)}<input type="search" id="query" placeholder="搜索夜王、角色或队友" aria-label="搜索夜王、角色或队友" value="${esc(queryFilter.query)}"></label>
    </header>
    <ul class="match-list">${historyRows()}</ul>
  </section>`;
}

let selectedMatch=null;
let selectedMember=0;
let previousFocus=null;
function modal(title,body,actions='',variant=''){
  if(!dialog.open) previousFocus=document.activeElement;
  dialog.inert=false;
  dialog.className=variant;
  dialog.innerHTML=`<div class="dialog-in"><header><h2 id="modal-title">${title}</h2>${iconButton('close','close','关闭')}</header>
    ${body}${actions?`<footer class="actions">${actions}</footer>`:''}</div>`;
  if(!dialog.open) dialog.showModal();
  dialog.scrollTop=0;
  $('.icon-button',dialog)?.focus({preventScroll:true});
}
function closeDialog(){
  if(!dialog.open)return;
  const content=dialog.firstElementChild;
  dialog.close();
  // Return focus immediately. Let the browser keep its exiting surface until
  // opacity finishes, without letting stale content accept a second click.
  dialog.inert=true;
  const fading=dialog.getAnimations?.().find(a=>a.transitionProperty==='opacity');
  const discard=()=>{if(!dialog.open && dialog.firstElementChild===content)content?.remove();};
  if(fading)fading.finished.then(discard,discard);
  else discard();
  if(previousFocus?.isConnected)previousFocus.focus({preventScroll:true});
}
function confirmModal(title,body,accept,variant=''){
  modal(title,body,btn('close','取消','plain')+accept,variant);
}
function showReport(match,position=0){
  selectedMatch=match;
  selectedMember=position;
  const group=match.players;
  const records=Object.entries(metrics).map(([key,label])=>({key,label,...summary(group,key)}));
  const explanations=records.filter(v=>v.reason).map(v=>`${v.label}${v.reason}，暂不计算这项占比。`).join('');
  const totals=records.map(({key,label,sum,missing})=>{
    const title=missing?'已记录'+label:'全队'+label;
    return `<div class="report-total"><small>${title}</small><strong>${missing===group.length?'未记录':number(sum)}</strong></div>`;
  }).join('');
  const pies=records.map(({key,label,shares,reason})=>`<figure class="member-pie" data-key="${key}">
    ${ring(shares,reason||pct(shares[position]),label+'占比',{interactive:true})}
  </figure>`).join('');
  const rows=group.map((p,i)=>`<button class="member-row" data-action="member" data-member="${i}" aria-pressed="${position===i}" style="--ink:${palette[i]}">
    <span class="member-id">${mark(i)}<span class="cell"><b>${esc(p.name)}</b><small>${esc(p.hero||role(i))}</small></span></span>
    ${records.map(({key,shares})=>`<span class="cell"><b>${number(p[key])}</b><small>${pct(shares[i])}</small></span>`).join('')}
    <span class="rate">${p.out!=null&&match.seconds?(p.out/match.seconds).toFixed(1):'—'}</span>
  </button>`).join('');
  const body=`<div class="report-line"><div class="slot">${status(match.result)}<h3>${esc(match.target)}</h3></div>
    <small>${match.date} · ${group.length} 人 · ${elapsed(match.seconds)}</small></div>
    <div class="breakdown">
      <div class="graphs">
        <div class="who" aria-live="polite" id="chart-name">${mark(position)}${esc(group[position].name)}</div>
        <div class="pies">${pies}</div>
        <div class="report-sums">${totals}</div>
      </div>
      <div class="member-table">
        <div class="member-head"><span>队员</span><span>输出</span><span>承伤</span><span>秒伤</span></div>
        ${rows}
      </div>
    </div>
    ${hint(explanations||'点击队员或图中的色块，查看该成员的两项占比。','chart')}`;
  const recorded=state.history.includes(match);
  modal('本局结算',body,(recorded?btn('delete','删除','danger plain','trash')+btn('edit','修改','outline','edit'):'')+btn('close','完成','primary'),'report');
  highlight(position);
}
function highlight(i){
  if(!selectedMatch||!selectedMatch.players[i])return;
  const p=selectedMatch.players[i];
  const duplicate=selectedMatch.players.filter(v=>v.name===p.name).length>1;
  $('#chart-name').innerHTML=mark(i)+esc(duplicate?role(i)+' · '+p.name:p.name);
  $$('.member-pie').forEach(fig=>{
    const item=summary(selectedMatch.players,fig.dataset.key);
    $('.ring-text strong',fig).textContent=item.reason||pct(item.shares[i]);
  });
  $$('[data-member]',dialog).forEach(el=>{
    el.classList.toggle('active',+el.dataset.member===i);
    if(el.matches('button'))el.setAttribute('aria-pressed',String(+el.dataset.member===selectedMember));
  });
}


function recordForm(edit=null){
  const n=edit?.players.length??3;
  const opt=(value,label,checked)=>`<option value="${value}" ${checked?'selected':''}>${label}</option>`;
  const input=(key,p,i)=>`<input type="number" data-field="${key}" placeholder="未知" inputmode="numeric" step="1" min="0" max="4294967295" aria-label="${role(i)}${metrics[key]}" value="${p?.[key]??''}">`;
  const rows=Array.from({length:6},(_,i)=>{
    const p=edit?.players[i];
    return `<div class="player-fields" ${i<n?'':'hidden'}>
      <input data-field="name" placeholder="${role(i)}" value="${esc(p?.name)}" maxlength="48" aria-label="${role(i)}昵称">
      <input data-field="hero" placeholder="角色" value="${esc(p?.hero)}" maxlength="48" aria-label="${role(i)}角色">
      ${input('out',p,i)}${input('in',p,i)}
    </div>`;
  });
  modal(edit?'修改战绩':'记录一局',`<form id="record-form" data-id="${edit?.id??''}">
    <div class="fields">
      <label>夜王或目标<input required name="target" maxlength="48" placeholder="例如 三头犬" value="${esc(edit?.target)}"></label>
      <label>对局结果<select name="outcome" required>${opt('','请选择',!edit)}${Object.entries(outcome).map(([key,name])=>opt(key,name,key===edit?.result)).join('')}</select></label>
      <label>队伍人数<select name="count">${[1,2,3,4,5,6].map(i=>opt(i,i+' 人',n===i)).join('')}</select></label>
      <label>对局时长<input name="duration" placeholder="分:秒，例如 30:00" value="${edit?.seconds?Math.floor(edit.seconds/60)+':'+String(edit.seconds%60).padStart(2,'0'):''}"></label>
    </div>
    <div class="player-fields input-labels"><span>昵称</span><span>角色</span><span>输出</span><span>承伤</span></div>
    ${rows.join('')}
    ${hint('第一行是自己。没有记录的数字留空，确认数值为零时填 0。')}
    <p role="alert" class="error" hidden></p></form>`,
    btn(edit?'returnReport':'close','取消','plain')+'<button class="btn primary" type="submit" form="record-form">保存战绩</button>','entry');
  $('input[name=target]',dialog).focus({preventScroll:true});
}
function readForm(form){
  const error=message=>{const p=$('.error',form);p.hidden=false;p.textContent=message;};
  const target=form.elements.target.value.trim();
  if(!target)return error('请填写夜王或目标名称。');
  const time=form.elements.duration.value.trim();
  let seconds=null;
  if(time){
    const parts=time.match(/^(\d{1,4})[:：]([0-5]\d)$/);
    if(!parts)return error('时长请按分和秒填写，例如 25:30。');
    seconds=+parts[1]*60+Number(parts[2]);
    if(seconds<1||seconds>86400)return error('对局时长应在 1 秒至 24 小时之间。');
  }
  const players=$$('.player-fields:not([hidden]):not(.input-labels)',form).map((row,i)=>{
    const [name,hero,out,taken]=$$('input',row).map(x=>x.value.trim());
    return {name:name||role(i),hero,out:out===''?null:+out,in:taken===''?null:+taken};
  });
  const index=state.history.findIndex(m=>m.id===Number(form.dataset.id));
  const next={target,result:form.elements.outcome.value,seconds,players,
    id:index<0?state.matchNext++:state.history[index].id,date:index<0?stamp():state.history[index].date};
  if(index<0)state.history.unshift(next);else state.history[index]=next;
  state.matchFilter='all';queryFilter.query='';render();showReport(next);
}
function optionRow(action,id,title,sub,isActive,picture){
  return `<button class="option-row" data-action="${action}" data-id="${id}" aria-pressed="${isActive}">
    ${icon(picture,24)}<span class="cell"><b>${esc(title)}</b><small>${esc(sub)}</small></span>
    ${isActive?icon('ready',21):icon('right',17)}</button>`;
}
function showPacks(){
  modal('切换整合包',`<div class="option-list">${state.packs.map(p=>{
    const s=state.saves.find(f=>f.id===p.saveId);
    return optionRow('usePack',p.id,p.name,`${p.enabled.length} 个模组 · ${s?s.name:'需选择存档'}`,p===pack(),p.icon);
  }).join('')}</div>${hint('每个整合包单独记住模组开关、加载顺序和游戏存档。')}`);
}
function showSaves(){
  modal('选择游戏存档',`<div class="option-list">${state.saves.map(s=>
    optionRow('useSave',s.id,s.name,'上次更新 · '+s.time,s===save(),'save')).join('')}</div>
    ${hint(`此处只显示独立副本。选择后，「${pack().name}」将使用该存档。`,'shield')}`,
    btn('create','新建副本','primary','plus'));
}
function createSave(){
  const name='冒险副本 '+state.saveNext;
  modal('新建存档副本',`<form id="create-form" class="fields vertical">
    <label>复制来源<select name="base"><option value="original">原版存档</option>${state.saves.map(s=>`<option value="${s.id}">${esc(s.name)}</option>`).join('')}</select></label>
    <label>新副本名称<input name="alias" required maxlength="24" value="${name}"></label>
    ${hint(`新副本将用于「${pack().name}」，原存档不会被改动。`,'shield')}
    <p role="alert" class="error" hidden></p></form>`,
    btn('close','取消','plain')+'<button class="btn primary" type="submit" form="create-form">创建并使用</button>');
  $('input[name=alias]',dialog).select();
}
function createFromForm(form){
  const name=form.elements.alias.value.trim(),error=$('.error',form);
  if(!name||name==='原版存档'||state.saves.some(s=>s.name===name)){
    error.hidden=false;error.textContent=name?'这个名字已被使用，请换一个。':'请填写副本名称。';return;
  }
  const id=state.saveNext++;
  const s={id:'copy'+id,name,file:'NRPABCDEF-'+String(id).padStart(2,'0')+'.sl2',time:stamp(),backups:[],base:form.elements.base.value};
  state.saves.unshift(s);pack().saveId=s.id;closeDialog();render();toast('已使用新副本「'+s.name+'」');
}
function checks(){
  const rows=[['游戏目录','已找到'],['模组加载器','已安装'],['已启用的模组',`${pack().enabled.length} 个`],['Steam 存档','已识别'],['独立存档',save()?.name??'尚未选择']];
  modal('启动检查',`<ul class="check-list">${rows.map(([k,v],i)=>{
    const ok=i!==4||save();
    return `<li>${icon(ok?'ready':'alert',19)}<b>${k}</b><span class="${ok?'':'amber-text'}">${esc(v)}</span></li>`;
  }).join('')}</ul>${hint('使用离线模式，不连接官方服务器。本页显示的是模拟检查结果。','shield')}`,
  save()?btn('close','知道了','primary'):btn('saves','选择存档','primary','folder'));
}
function launch(){
  if(!save())return showSaves();
  const now=stamp();
  state.logs.unshift([now,pack().name,save().name]);
  modal('模拟启动成功',`<div class="intro"><span class="big-status">${icon('ready',34)}</span><h3>${pack().name}</h3>
    <p>启用 ${pack().enabled.length} 个模组 · 使用「${esc(save().name)}」</p></div>
    ${hint('这里是交互预览，不会打开游戏或写入存档。可以继续查看三人局的示例结算。')}`,
    btn('close','返回首页','plain')+btn('simulate','查看示例结算','primary','trophy'));
}
function settings(){
  modal('设置与记录',`<div class="option-list settings-list">
    ${optionRow('checks','check','启动检查','游戏、模组和存档的状态',false,'ready')}
    ${optionRow('path','path','Steam 存档位置','查看自动识别的目录',false,'folder')}
    ${optionRow('logs','logs','启动记录','查看使用过的整合包与存档',false,'rewind')}
    ${optionRow('source','source','战绩来源','查看手动记录与结算文件说明',false,'chart')}
    ${optionRow('about','about','关于演示模式','查看说明或重置所有示例',false,'eye')}
  </div>`);
}
function about(){
  modal('演示模式',`<div class="copy-body"><p>这是 NIGHTFERRY 的界面预览。游戏、模组、账号和战绩都是示例。</p>
    <p>可以试着打开模组、切换存档或修改一局战绩。所有操作只在本页生效，刷新后还原。</p></div>`,
    btn('reset','重置预览','plain','refresh')+btn('close','知道了','primary'));
}
function source(){
  modal('战绩从哪里来？',`<div class="copy-body"><h3>手动记录</h3><p>在「战绩」点「记录一局」，填入每位队员的输出和承伤。没有的数据可以留空。</p>
    <h3>接收结算文件</h3><p>管理器可以接收兼容工具写入的本地结算文件。当前不会直接从游戏或 Steam 存档中读取伤害。</p>
    ${hint('演示页面只用内置示例，不读取本机文件。')}</div>`,btn('close','知道了','outline')+btn('record','记录一局','primary','plus'));
}


function backupList(s){
  modal('选择备份',`<div class="option-list">${s.backups.map((t,i)=>optionRow('confirmRestore',s.id+'_'+i,t,s.name,false,'rewind')).join('')}</div>
    ${hint('还原前会自动保留一份当前副本。')}`);
}
const savePath='%APPDATA%\\Nightreign\\76561198000000000';
function pathDialog(){
  modal('Steam 存档位置',`<div class="copy-body"><p>已找到演示账号的存档目录。</p><code class="code-line">${savePath}</code>
    ${hint('这是 Windows 路径示例。预览不会读取你的硬盘。')}</div>`,
    btn('close','关闭','plain')+btn('copy','复制路径','primary','copy'));
}
async function copyLine(){
  const node=$('.code-line',dialog);
  try{
    await navigator.clipboard.writeText(node.textContent);
    if(node.isConnected) $('[data-action=copy]',dialog).textContent='已复制';
  }catch{
    if(!node.isConnected)return;
    const range=document.createRange();range.selectNodeContents(node);
    const selection=window.getSelection();selection.removeAllRanges();selection.addRange(range);
    $('[data-action=copy]',dialog).textContent='已选中，请手动复制';
  }
}
function showLogs(){
  modal('启动记录',`<ul class="log-list">${state.logs.map(([date,group,s])=>
    `<li><span class="cell"><b>${esc(group)}</b><small>存档 · ${esc(s)}</small></span><small>${date}</small></li>`).join('')}</ul>`+
    hint('这里记录模拟启动，胜负和伤害请到「战绩」查看。'),btn('toHistory','查看战绩','primary','trophy'));
}
let timer,toastStart,remaining=0;
const notice=$('#toast');
function resumeToast(){
  if(!notice.hasAttribute('data-visible')||document.hidden)return;
  toastStart=performance.now();
  timer=setTimeout(()=>{timer=null;notice.removeAttribute('data-visible');},remaining);
}
document.addEventListener('visibilitychange',()=>{
  if(document.hidden&&timer!=null){
    clearTimeout(timer);timer=null;
    remaining=Math.max(0,remaining-(performance.now()-toastStart));
  }else if(!document.hidden&&timer==null)resumeToast();
});
function toast(message){
  clearTimeout(timer);timer=null;remaining=2200;
  notice.textContent=message;
  notice.setAttribute('data-visible','');
  resumeToast();
}
let page='home';
function render(){
  const view={home,mods:modPage,share:exchangePage,saves:savePage,history:historyPage}[page];
  main.innerHTML=view();
  if(page==='home')$('.scene',main).prepend($('#scene-image').content.cloneNode(true));
  $('#nav').dataset.page=page;
  $$('#nav a').forEach(a=>{
    if(a.dataset.route===page)a.setAttribute('aria-current','page');
    else a.removeAttribute('aria-current');
  });
}
function navigate(to,write=true){
  const next=to==='report'?'history':(Object.hasOwn(pages,to)?to:'home');
  if(dialog.open)closeDialog();
  if(next!==page){queryFilter.query='';state.matchFilter='all';state.modFilter='all';}
  page=next;
  if(write&&location.hash!=='#'+page){
    try{window.history.pushState(null,'','#'+page);}catch{location.hash=page;}
  }
  render();
  if(window.scrollY)window.scrollTo({top:0,behavior:'instant'});
  if(to==='report')showReport(state.history[0]??sample);
}
function rerenderFocus(el){
  const {action,id,step}=el.dataset;
  render();
  const next=$$('[data-action]',main).find(x=>x.dataset.action===action&&x.dataset.id===id&&x.dataset.step===step);
  if(next&&!next.disabled)next.focus({preventScroll:true});
}
function notifyAndRender(msg){
  closeDialog();render();toast(msg);
}
const actions={
  close:closeDialog, settings, about, source, launch, checks, ...exchangeActions,
  packs:showPacks, saves:showSaves, logs:showLogs, create:createSave, path:pathDialog, copy:copyLine,
  home:()=>navigate('home'),toMods:()=>navigate('mods'),toHistory:()=>navigate('history'),
  simulate:()=>showReport(sample),
  scan:()=>toast('已重新扫描，找到原版存档和 '+state.saves.length+' 个副本'),
  usePack:el=>{
    state.packId=el.dataset.id;state.modFilter='all';state.exchange.code='';
    notifyAndRender('已切换到「'+pack().name+'」'+(save()?'':'，请选择存档'));
    if(!save()&&page!=='home'&&page!=='share')showSaves();
  },
  useSave:el=>{
    pack().saveId=el.dataset.id;notifyAndRender('已使用「'+save().name+'」');
  },
  toggle:el=>{
    state.exchange.code='';
    const id=el.dataset.id,group=pack();
    if(group.enabled.includes(id))group.enabled=group.enabled.filter(x=>x!==id);
    else group.enabled.push(id);
    const enabled=group.enabled.includes(id);
    el.setAttribute('aria-checked',String(enabled));
    if(page==='mods'){
      $('#mod-count').textContent=modCount();
      if(state.modFilter==='all')el.closest('.mod-row').classList.toggle('disabled-mod',!enabled);
      else{
        $('#mod-results').innerHTML=modResults();
        $('.segments button[aria-pressed=true]',main).focus({preventScroll:true});
      }
    }
  },
  move:el=>{
    state.exchange.code='';
    const list=pack().order,from=list.indexOf(el.dataset.id),to=from+Number(el.dataset.step);
    if(to<0||to>=list.length)return;
    [list[from],list[to]]=[list[to],list[from]];rerenderFocus(el);
  },
  modFilter:el=>{
    state.modFilter=el.dataset.id;
    const tab=$('.segments [data-id="'+state.modFilter+'"]',main);
    selectTab(tab);$('#mod-results').innerHTML=modResults();
    if(!el.isConnected)tab.focus({preventScroll:true});
  },
  metric:el=>{
    if(state.metric===el.dataset.id)return;
    state.metric=el.dataset.id;
    selectTab(el);
    $('.metric-values').innerHTML=recentValues(state.history[0]);
  },
  backup:el=>{
    const s=state.saves.find(x=>x.id===el.dataset.id);
    s.backups.unshift(stamp());render();toast(`已备份「${s.name}」`);
  },
  backups:el=>backupList(state.saves.find(x=>x.id===el.dataset.id)),
  confirmRestore:el=>{
    const [id,i]=el.dataset.id.split('_'),s=state.saves.find(x=>x.id===id);
    confirmModal('还原这个副本？',`<p>将「${esc(s.name)}」还原至 ${s.backups[i]}，并自动备份当前进度。</p>`,
      btn('restore','确认还原','primary','rewind',`data-id="${id}_${i}"`));
  },
  restore:el=>{
    const [id,i]=el.dataset.id.split('_'),s=state.saves.find(x=>x.id===id);
    const time=s.backups[i];s.backups.unshift(stamp());s.time=time;
    notifyAndRender('已还原「'+s.name+'」并保留当前进度');
  },
  report:el=>showReport(state.history.find(m=>m.id===+el.dataset.id),+(el.dataset.member??0)),
  member:el=>{selectedMember=Number(el.dataset.member);highlight(selectedMember);},
  matchFilter:el=>{
    state.matchFilter=el.dataset.id;selectTab(el);
    $('.match-list').innerHTML=historyRows();
  },
  clearFilters:()=>{
    queryFilter.query='';$('#query').value='';
    const first=$('[data-action=matchFilter][data-id=all]',main);
    actions.matchFilter(first);first.focus({preventScroll:true});
  },
  record:()=>recordForm(),edit:()=>recordForm(selectedMatch),
  returnReport:()=>showReport(selectedMatch,selectedMember),
  delete:()=>modal('删除这局战绩？',`<p>将移除「${esc(selectedMatch.target)}」的这条示例记录，游戏存档不受影响。</p>`,
    btn('returnReport','取消','plain')+btn('remove','确认删除','destructive')),
  remove:()=>{
    state.history=state.history.filter(m=>m.id!==selectedMatch.id);selectedMatch=null;
    notifyAndRender('这局战绩已删除');
  },
  reset:()=>{
    state=initialState();queryFilter.query='';selectedMatch=null;navigate('home');toast('已恢复所有示例');
  }
};
$('#nav').innerHTML=Object.entries(pages).map(([id,[text,picture]])=>`<a href="#${id}" data-route="${id}">${icon(picture,19)}<span>${text}</span></a>`).join('');
$$('[data-icon]').forEach(el=>el.innerHTML=icon(el.dataset.icon,16));
document.addEventListener('click',event=>{
  const route=event.target.closest('[data-route]');
  if(route&&!event.ctrlKey&&!event.metaKey){event.preventDefault();navigate(route.dataset.route);return;}
  const target=event.target.closest('[data-action]');
  if(target&&!target.disabled){actions[target.dataset.action]?.(target);return;}
  if(event.target===dialog&&dialog.open){
    const rect=dialog.getBoundingClientRect();
    if(event.clientX<rect.left||event.clientX>rect.right||event.clientY<rect.top||event.clientY>rect.bottom)closeDialog();
  }
});
dialog.addEventListener('cancel',e=>{e.preventDefault();closeDialog();});
dialog.addEventListener('submit',e=>{
  e.preventDefault();
  if(e.target.id==='create-form')createFromForm(e.target);
  if(e.target.id==='record-form')readForm(e.target);
});
dialog.addEventListener('change',e=>{
  if(e.target.name==='count'){
    $$('.player-fields:not(.input-labels)',dialog).forEach((r,i)=>{
      r.hidden=i>=Number(e.target.value);$$('input',r).forEach(input=>input.disabled=r.hidden);
    });
  }
});
for(const event of ['pointerover','pointerout']){
  dialog.addEventListener(event,e=>{
    const target=e.target.closest('[data-action="member"]');
    if(!fineHover?.matches||document.body.hasAttribute('data-playing')||e.pointerType==='touch'||!target||target.contains(e.relatedTarget))return;
    highlight(event==='pointerover'?Number(target.dataset.member):selectedMember);
  });
}
main.addEventListener('input',e=>{
  if(e.target.id==='receive-code'){
    state.exchange.draft=e.target.value;
    $('#receive-error').hidden=true;
  }
  if(e.target.id==='query'){queryFilter.query=e.target.value;$('.match-list').innerHTML=historyRows();}
});
window.addEventListener('hashchange',()=>{
  const route=location.hash.slice(1);
  if(route!=='content'&&route!==page)navigate(route,false);
});
navigate(location.hash.slice(1),false);
