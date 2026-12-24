'use strict';

// The NF1 envelope is real. The example sources and the files represented
// below are fixtures. Nothing is downloaded or added to a game installation.
const guestPack=()=>({
  id:'guest',name:'好友的远征',icon:'team',saveId:null,
  enabled:['stats','map2','glow'],order:['stats','map2','glow']
});
const demoFile=id=>'Nightferry preview fixture / '+id+' / '+mods[id].version;
const fileNumbers={co:1,stats:2,map:3,view:4,light:5,map2:6,glow:7};

async function demoManifest(group,codec){
  const entries=await Promise.all(group.order.map(async id=>({
    name:mods[id].name,version:mods[id].version,enabled:group.enabled.includes(id),
    kind:'package',source:'nexus',domain:'eldenringnightreign',
    mod_id:900000+fileNumbers[id==='map2'?'map':id],file_id:990000+fileNumbers[id],
    sha256:await codec.digest(demoFile(id))
  })));
  return {pack:{schema:1,id:'demo-'+group.id,name:group.name,version:'1.0.0',
    game:'nightreign',game_version:'1.03.5',me3_version:'0.14.0',description:'NIGHTFERRY 界面演示，来源和文件均为示例。'},
    mods:entries,config:[]};
}
function exchangePage(){
  const x=state.exchange;
  const group=pack();
  return `${header('分享与安装',btn('home','返回首页','outline','home'),'把整合包发给好友，或用好友发来的分享码安装模组。')}
    <div class="exchange" data-intent="${x.tab}">
      <section class="panel send-panel" aria-labelledby="send-title">
        <header><h2 id="send-title">${icon('share',20)}分享模组</h2>${textButton('packs','切换整合包')}</header>
        <div class="exchange-body">
          <div class="share-title"><strong>${esc(group.name)}</strong><small>${modCount()}</small></div>
          <ul class="share-items">${group.order.map(id=>`<li>${modBadge(id)}<span>${esc(mods[id].name)}</span>
            <small>v${esc(mods[id].version)}</small><small class="${group.enabled.includes(id)?'mint':''}">${group.enabled.includes(id)?'已启用':'已关闭'}</small></li>`).join('')}</ul>
          ${hint('分享码包含模组清单、开关和加载顺序，不含文件、账号和存档。','shield')}
          ${x.code?`<label class="code-field">已生成分享码<textarea id="generated-code" readonly rows="2" spellcheck="false">${esc(x.code)}</textarea></label>
            <div class="actions">${btn('testCode','试用此码','outline','install')}${btn('copyShare','复制分享码','primary','copy')}</div>`:
            btn('generateShare','生成分享码','primary','share')}
          <p class="error" role="alert" id="send-error" hidden></p>
        </div>
      </section>
      <section class="panel receive-panel" aria-labelledby="receive-title">
        <header><h2 id="receive-title">${icon('install',21)}安装模组</h2>
          <button type="button" class="text-button" data-action="exampleCode">${icon('book',16)}使用示例码</button></header>
        <div class="exchange-body">
          <label class="code-field">好友的分享码
            <textarea id="receive-code" rows="4" maxlength="6000000" placeholder="粘贴以 NF1. 开头的分享码" spellcheck="false" autocapitalize="off" autocomplete="off">${esc(x.draft)}</textarea>
          </label>
          <p class="error" id="receive-error" role="alert" hidden></p>
          ${btn('inspectCode','查看安装计划','primary','arrow')}
          <ol class="how-to">
            <li><b>核对模组</b><small>确认来源和版本，已有的文件可以跳过。</small></li>
            <li><b>补齐文件</b><small>从 Nexus Mods 手动下载，再导入管理器核对文件。</small></li>
            <li><b>安装整合包</b><small>校验通过后使用整合包，首次启动时选择存档。</small></li>
          </ol>
        </div>
      </section>
    </div>
    <div class="page-last">${hint('演示模式只使用示例文件，不会下载模组或更改游戏目录。','eye')}</div>`;
}
function openExchange(tab){
  state.exchange.tab=tab;
  navigate('share');
  if(tab==='receive'&&window.innerWidth>880)$('#receive-code').focus({preventScroll:true});
}
function exchangeError(id,message){
  const note=$('#'+id+'-error');
  if(note){note.hidden=false;note.textContent=message.slice(0,280);}
}
async function codeTask(button,task,side){
  const x=state.exchange;
  const submitted=x.draft;
  const current=()=>button.isConnected && state.exchange===x && (side==='send'||x.draft===submitted);
  button.disabled=true;
  const note=$('#'+side+'-error');
  if(note)note.hidden=true;
  try{
    if(!globalThis.crypto?.subtle||typeof CompressionStream==='undefined'||typeof DecompressionStream==='undefined'){
      throw new Error('请在支持本地压缩和文件校验的新版浏览器中打开预览。');
    }
    const codec=shareCodec();
    const apply=await task(codec);
    if(current()&&!dialog.open)apply();
  }catch(error){
    if(current())exchangeError(side,error.message||'分享码处理失败，请重新粘贴完整内容。');
  }finally{button.disabled=false;}
}
function setDraft(code){
  const input=$('#receive-code');
  state.exchange.draft=input.value=code;
  $('#receive-error').hidden=true;
  const next=$('[data-action=inspectCode]');
  if(window.innerWidth<=880)input.scrollIntoView({block:'center'});
  next.focus({preventScroll:true});
}
async function copyShare(){
  const node=$('#generated-code');
  const button=$('[data-action=copyShare]');
  try{
    await navigator.clipboard.writeText(node.value);
    if(button.isConnected)button.innerHTML=icon('check',17)+'已复制';
  }catch{
    if(!node.isConnected)return;
    node.focus();node.select();
    button.textContent='已选中，请手动复制';
  }
}
async function planFor(manifest,codec){
  const incoming=manifest.mods.filter(m=>m.enabled);
  const installed=state.exchange.received?[...modIds,'map2','glow']:modIds;
  const library=await Promise.all(installed.map(async id=>({name:mods[id].name,version:mods[id].version,hash:await codec.digest(demoFile(id))})));
  const rows=incoming.map(m=>{
    const exact=library.some(file=>file.hash===m.sha256?.toLowerCase());
    const other=library.find(f=>f.name===m.name);
    const status=exact?'本地已有':other&&m.version&&other.version!==m.version?'版本不同':m.source==='bundled'?'需随包文件':'缺少文件';
    return {...m,status,previous:other?.version};
  });
  const guest=await demoManifest(guestPack(),codec);
  const isGuest=manifest.pack.id===guest.pack.id && rows.length===guest.mods.length &&
    rows.every((m,i)=>m.sha256===guest.mods[i].sha256&&m.name===guest.mods[i].name&&m.version===guest.mods[i].version&&m.source===guest.mods[i].source);
  return {name:manifest.pack.name,rows,isGuest};
}
function showPlan(plan){
  const missing=plan.rows.filter(m=>m.status!=='本地已有');
  const ready=missing.length===0;
  const rows=plan.rows.map(m=>{
    const versions=m.status==='版本不同'?'v'+esc(m.previous)+' → v'+esc(m.version):m.version?'v'+esc(m.version):'版本未知';
    return `<li><span class="cell"><b>${esc(m.name)}</b><small>${m.source==='nexus'?'Nexus Mods':'随包提供'} · ${versions}</small></span>
      <span class="${m.status==='本地已有'?'mint':'amber-text'}">${m.status}</span></li>`;
  }).join('');
  const note=!plan.rows.length?'这份清单没有启用的模组。':
    ready?'文件已齐全，无需重复下载。':
    plan.isGuest?'在演示中用内置示例代替下载的文件，校验后再安装。':'外部清单仅供预览。管理真实文件请使用桌面端，或返回选择「使用示例码」体验安装。';
  const next=plan.isGuest?(ready?btn('useInstalled','查看已安装模组','primary','cube'):btn('importExample','模拟导入文件','primary','install')):'';
  modal('安装计划',`<div class="share-title"><strong>${esc(plan.name)}</strong><small>启用 ${plan.rows.length} 个 · 待补齐 ${missing.length} 个</small></div>
    <ul class="plan-list">${rows}</ul>${hint(note,'shield')}`,
    btn('close',next?'返回':'完成',next?'plain':'primary')+next,'entry');
}
const exchangeActions={
  share:()=>openExchange('send'),
  install:()=>openExchange('receive'),
  generateShare:button=>codeTask(button,async codec=>{
    const code=await codec.encodeShareCode(await demoManifest(pack(),codec));
    return ()=>{state.exchange.code=code;render();$('[data-action=copyShare]').focus();};
  },'send'),
  exampleCode:button=>codeTask(button,async codec=>{
    const code=await codec.encodeShareCode(await demoManifest(guestPack(),codec));
    return ()=>setDraft(code);
  },'receive'),
  testCode:()=>setDraft(state.exchange.code),
  copyShare,
  inspectCode:button=>{
    if(!state.exchange.draft.trim()){exchangeError('receive','请先粘贴分享码，或点击「使用示例码」。');return;}
    return codeTask(button,async codec=>{
      const manifest=await codec.decodeShareCode(state.exchange.draft);
      const plan=await planFor(manifest,codec);
      return ()=>showPlan(plan);
    },'receive');
  },
  importExample:async button=>{
    button.disabled=true;
    try{
      const codec=shareCodec(),manifest=await codec.decodeShareCode(state.exchange.draft);
      const plan=await planFor(manifest,codec);
      if(!button.isConnected||!dialog.open)return;
      if(!plan.isGuest)return showPlan(plan);
      modal('示例文件校验通过',`<div class="intro"><span class="big-status">${icon('shield',30)}</span>
        <h3>好友的远征</h3><p>已核对 3 个示例模组。原来的整合包和存档都会保留。</p></div>`,
        btn('close','取消','plain')+btn('installExample','模拟安装','primary','install'));
    }catch{
      if(button.isConnected&&dialog.open)modal('文件不匹配','<p>请重新读取示例码，检查模组版本。</p>',btn('close','返回'));
    }finally{button.disabled=false;}
  },
  installExample:()=>{
    if(!state.packs.some(p=>p.id==='guest'))state.packs.push(guestPack());
    state.exchange.received=true;
    modal('模拟安装完成',`<div class="intro"><span class="big-status">${icon('ready',32)}</span>
      <h3>好友的远征</h3><p>已添加到演示整合包列表。使用前记得选择独立存档。</p></div>`,
      btn('close','完成','plain')+btn('useInstalled','使用并查看模组','primary','cube'));
  },
  useInstalled:()=>{
    if(!state.packs.some(p=>p.id==='guest'))return;
    state.packId='guest';state.exchange.code='';navigate('mods');
  }
};
