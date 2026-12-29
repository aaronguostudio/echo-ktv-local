// Fault: an accepted control never wakes a connected display, leaving it waiting for polling.
import assert from 'node:assert/strict';
import {once} from 'node:events';
import {spawn} from 'node:child_process';
import {mkdtempSync,rmSync} from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import net from 'node:net';
import {setTimeout as wait} from 'node:timers/promises';
const dir=mkdtempSync(path.join(os.tmpdir(),'echo-signal-'));
const local=net.createServer();
local.listen(0,'127.0.0.1');
await once(local,'listening');
const port=local.address().port;
await new Promise(done=>local.close(done));
const base='http://127.0.0.1:'+port;
const cmd=['sh','start.sh','--engine','rust','--push'];
const p=spawn(cmd[0],[...cmd.slice(1),'--local','--no-worker','--port',String(port),'--data',dir+'/data','--media',dir+'/media'],{stdio:'inherit'});
let ws;
try {
  for(let i=0;i<150;i++){
    if(await fetch(base+'/api/state').then(r=>r.ok).catch(()=>false))break;
    await wait(80);
  }
  const before=await (await fetch(base+'/api/state')).json();
  assert.equal(before.lyrics,true);
  ws=new WebSocket(base.replace('http:','ws:')+'/events');
  await once(ws,'open',{signal:AbortSignal.timeout(3000)});
  const signal=once(ws,'message',{signal:AbortSignal.timeout(3000)});
  const res=await fetch(base+'/api/command',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({action:'lyrics',value:false})});
  assert.equal(res.status,200);
  assert.equal((await signal)[0].data,'changed');
  const after=await (await fetch(base+'/api/state')).json();
  assert.equal(after.lyrics,false);
  assert.equal(after.volume,before.volume);
  console.log('PASS optional display notification after accepted command');
} finally {
  ws?.close();
  if (p.exitCode===null) {p.kill();await once(p,'exit');}
  rmSync(dir,{recursive:true,force:true});
}
