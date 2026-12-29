// Time the HTTP request to the actual <video> event in a muted Chrome /tv page.
// A missed notification must not pass silently by using the heartbeat as a substitute.
import assert from 'node:assert/strict';
import {chromium} from 'playwright';
import {once} from 'node:events';
import {spawn,execFileSync} from 'node:child_process';
import {mkdtempSync,rmSync,writeFileSync,mkdirSync,copyFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import path from 'node:path';
import net from 'node:net';
import {setTimeout as wait} from 'node:timers/promises';
const baseline=path.resolve(process.argv[2]);
const rounds=Number(process.argv[3]||3);
const count=Number(process.argv[4]||20);
assert.ok(count%2===0 && count>0 && rounds>0);
const temp=mkdtempSync(path.join(tmpdir(),'echo-display-'));
const mediaFile=path.join(temp,'fixture.mp4');
const id='echo0000000';
const variants=['Python/poll','Rust/poll','Python/push','Rust/push'];
let browser;
async function measure(variant,round){
  const python=variant.startsWith('Python');
  const push=variant.endsWith('/push');
  const work=mkdtempSync(path.join(temp,'room-'));
  const media=path.join(work,'music');
  const song=path.join(media,id);
  mkdirSync(song,{recursive:true});
  for (const channel of ['original','instrumental']) copyFileSync(mediaFile,path.join(song,channel+'.mp4'));
  writeFileSync(path.join(song,'metadata.json'),JSON.stringify({id,artist:'Echo',title:'Fixture',duration:60,kind:'伴奏'}));
  const local=net.createServer();
  local.listen(0,'127.0.0.1'); await once(local,'listening');
  const port=local.address().port;
  await new Promise(done=>local.close(done));
  const base='http://127.0.0.1:'+port;
  const args=python?[path.join(baseline,'.core-venv/bin/python'),'-Bu',...(push?['benchmarks/python_push.py',path.join(baseline,'servers/python')]:[path.join(baseline,'servers/python/home.py')])]:
             ['servers/rust/target/release/echo-ktv-rs',...(push?['--push']:[])];
  if (!python||!push)args.push('--local','--no-worker');
  args.push('--data',path.join(work,'data'),'--media',media,'--port',String(port));
  const env={...process.env,HOME:work,ECHO_CORE:'1',ECHO_LIBRARY:'0',ECHO_YOUTUBE:'0',ECHO_BILIBILI:'0'};
  const proc=spawn(args[0],args.slice(1),{env,stdio:['ignore','ignore','inherit']});
  let page;
  try {
    for(let j=0;j<180;j++){
      if(proc.exitCode!==null)throw Error('failed startup '+variant);
      if(await fetch(base+'/api/state').then(r=>r.ok).catch(()=>false))break;
      await wait(80);
    }
    const resp=await fetch(base+'/api/command',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({action:'add',id})});
    assert.equal(resp.status,200);
    const key=(await resp.json()).current.key;
    page=await browser.newPage({viewport:{width:1280,height:720}});
    const errors=[];
    const signals=[];
    page.on('pageerror',e=>errors.push(e.message));
    page.on('websocket',ws=>ws.on('framereceived',f=>{if(f.payload==='changed')signals.push(f.payload);}));
    await page.addInitScript(()=>{
      document.addEventListener('loadstart',e=>{if(e.target instanceof HTMLMediaElement)e.target.muted=true;},true);
    });
    await page.goto(base+'/tv');
    await page.waitForFunction(()=>{const v=document.querySelector('video');return !v.paused && v.currentTime>.45;},null,{timeout:9000});
    const samples=await page.evaluate(async ({key,count})=>{
      const v=document.querySelector('video');
      const rows=[];
      // Identical command schedule. Permute the phases within each 180 ms heartbeat.
      const initial=performance.getEntriesByType('resource').filter(r=>r.name.endsWith('/api/screen')).at(-1).startTime;
      const first=initial+180*Math.ceil((performance.now()-initial+50)/180);
      for(let i=0;i<count;i++){
        const pause=i%2===0;
        const at=first+i*180+((i*7)%count+.5)*180/count;
        await new Promise(r=>setTimeout(r,Math.max(0,at-performance.now())));
        if (v.paused===pause)throw Error('wrong initial state');
        const event=new Promise((resolve,reject)=>{
          const timer=setTimeout(()=>reject(Error('no observed video event')),2300);
          v.addEventListener(pause?'pause':'playing',()=>{clearTimeout(timer);resolve(performance.now());},{once:true});
        });
        const t=performance.now();
        const r=await fetch('/api/command',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({action:'pause',value:pause,key})});
        const state=await r.json();
        if(!r.ok || state.paused!==pause || state.current.key!==key)throw Error('incorrect acknowledgment');
        const changed=await event;
        if(v.paused!==pause)throw Error('display wrong');
        rows.push({pause,ms:+(changed-t).toFixed(2),scheduleLag:+(t-at).toFixed(2)});
      }
      return rows;
    },{key,count});
    assert.deepEqual(errors,[]);
    if(push)assert.ok(signals.length>=count,'missed change notifications '+signals.length+' of '+count);
    else assert.equal(signals.length,0);
    const sorted=samples.map(r=>r.ms).sort((a,b)=>a-b);
    const median=(sorted[count/2-1]+sorted[count/2])/2;
    console.log(JSON.stringify({variant,round,ms:{median:+median.toFixed(2),p95:sorted[Math.ceil(count*.95)-1],max:sorted.at(-1)},signals:signals.length,samples}));
  } finally {
    await page?.close();
    if(proc.exitCode===null && !proc.signalCode){const close=once(proc,'exit');proc.kill();await close;}
  }
}
try{
  execFileSync('ffmpeg',['-nostdin','-v','error','-f','lavfi','-i','color=c=black:s=640x360:r=24:d=60','-f','lavfi','-i','sine=frequency=310:d=60','-c:v','libx264','-threads','2','-c:a','aac',mediaFile]);
  browser=await chromium.launch({headless:true,channel:'chrome',args:['--mute-audio','--autoplay-policy=no-user-gesture-required','--disable-background-timer-throttling']});
  for(let r=0;r<rounds;r++){
    const order=r%2?[...variants].reverse():[...variants];
    if(r%4>=2)order.push(...order.splice(0,2));
    for(const variant of order)await measure(variant,r+1);
  }
}finally{
  await browser?.close();
  rmSync(temp,{recursive:true,force:true});
}
