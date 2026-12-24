// Optional offline walkthrough. It uses the same controls as a real click.
// The standard preview never loads this script.
(() => {
  const reduce=window.matchMedia?.('(prefers-reduced-motion: reduce)');
  if(reduce?.matches||location.hash)return;
  const steps=[
    [600,'.switch[data-id="map"]'],
    [350,'.switch[data-id="map"]'],
    [500,'[data-action="metric"][data-id="in"]'],
    [900,'.last-panel header [data-action="report"]'],
    [1000,'.member-row[data-member="1"]'],
    [800,'.member-row[data-member="2"]'],
    [900,'dialog footer [data-action="close"]'],
    [450,'[data-action="metric"][data-id="out"]']
  ];
  const badge=$('.demo-label');
  const title=badge.title;
  const oldText=badge.lastChild.textContent;
  const pointer=document.createElement('div');
  pointer.className='demo-pointer';
  pointer.setAttribute('aria-hidden','true');
  pointer.innerHTML='<svg width="24" height="28" viewBox="0 0 24 28"><path fill="white" stroke="#06101d" stroke-width="1.6" stroke-linejoin="round" d="M2 1 21 17l-8 .5 4.5 8-4.5 2-4.5-9L2 24Z"/></svg>';
  if(pointer.showPopover)pointer.setAttribute('popover','manual');
  const abort=new AbortController();
  const signal=abort.signal;
  const wait=ms=>new Promise(resolve=>setTimeout(resolve,ms));
  function stop(){
    if(signal.aborted)return;
    abort.abort();
    document.body.removeAttribute('data-playing');
    $$('[data-demo-press]').forEach(el=>el.removeAttribute('data-demo-press'));
    pointer.remove();
    badge.title=title;
    badge.lastChild.textContent=oldText;
  }
  function raise(){
    if(pointer.showPopover){
      if(pointer.matches(':popover-open'))pointer.hidePopover();
      pointer.showPopover();
    }
  }
  function aim(node){
    const bounds=node.getBoundingClientRect();
    const x=bounds.left+bounds.width/2;
    const y=bounds.top+bounds.height/2;
    pointer.style.transform='translate3d('+Math.round(x)+'px,'+Math.round(y)+'px,0)';
  }
  async function play(){
    if(document.hidden)await new Promise(resolve=>document.addEventListener('visibilitychange',resolve,{once:true}));
    if(signal.aborted)return;
    document.body.setAttribute('data-playing','');
    badge.title='点击或按键即可接管';
    badge.lastChild.textContent='演示中';
    setInput('pointer');
    aim($('.launch'));
    document.body.append(pointer);
    raise();
    for(const [pause,selector] of steps){
      await wait(pause);
      if(signal.aborted)return;
      const node=$(selector);
      if(!node)return;
      const rect=node.getBoundingClientRect();
      const bottom=innerHeight-(innerWidth<=680&&!dialog.open?70:0);
      const box=dialog.open?dialog.getBoundingClientRect():{top:0,bottom};
      if(rect.top<box.top||rect.bottom>box.bottom)node.scrollIntoView({block:'center',behavior:'instant'});
      aim(node);
      await wait(300);
      if(signal.aborted)return;
      pointer.setAttribute('data-pressed','');
      node.setAttribute('data-demo-press','');
      await wait(125);
      if(signal.aborted)return;
      const wasOpen=dialog.open;
      pointer.removeAttribute('data-pressed');
      node.removeAttribute('data-demo-press');
      node.click();
      if(wasOpen!==dialog.open)raise();
    }
    await wait(400);
  }
  // Hand over immediately, preserving the state on screen and the user's click.
  for(const event of ['pointerdown','keydown','wheel','touchstart','resize','pagehide']){
    window.addEventListener(event,stop,{capture:true,passive:true,signal});
  }
  reduce?.addEventListener('change',stop,{signal});
  document.addEventListener('visibilitychange',()=>{if(document.hidden)stop();},{signal});
  play().finally(stop);
})();
