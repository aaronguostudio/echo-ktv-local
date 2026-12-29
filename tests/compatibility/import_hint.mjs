// Fault: the empty room tells users to import into a different installation.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { existsSync, mkdtempSync, rmSync } from 'node:fs';
import net from 'node:net';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { chromium } from 'playwright';
import waitForRoom from '../wait-for-room.cjs';

const rust = process.env.ECHO_ENGINE === 'rust';
const folder = rust ? 'EchoKTV-RS' : 'EchoKTV';
const setting = rust ? 'ECHO_RUST_MEDIA' : 'ECHO_MEDIA';
const browser = await chromium.launch({channel: 'chrome', args: ['--mute-audio']});
let failed = false;
try {
  for (const custom of [false, true]) {
    const home = mkdtempSync(path.join(tmpdir(), 'echo-isolated-home-'));
    const probe = net.createServer().listen(0, '127.0.0.1');
    await once(probe, 'listening');
    const port = probe.address().port;
    await new Promise(resolve => probe.close(resolve));
    const base = 'http://127.0.0.1:' + port;
    const env = {...process.env, HOME: home};
    delete env.ECHO_DATA;
    delete env.ECHO_MEDIA;
    delete env.ECHO_RUST_DATA;
    delete env.ECHO_RUST_MEDIA;
    const media = path.join(home, custom ? 'private-folder' : 'Music/' + folder);
    if (custom) env[setting] = media;
    const server = spawn('sh', ['start.sh','--port', String(port), '--local', '--no-worker'], {env});
    try {
      await waitForRoom(server, base, 1000);
      assert.ok(existsSync(path.join(media, '待导入')));
      assert.ok(!existsSync(path.join(home,'Music', rust ? 'EchoKTV' : 'EchoKTV-RS')));
      for (const [lang, button, parent] of [['en','Import a backing track','Music'],['zh','导入自己的伴奏','音乐']]) {
        const phone = await browser.newPage({viewport: {width:390,height:844}});
        await phone.goto(base + '/?lang=' + lang);
        await phone.getByRole('button', {name: button, exact: true}).click();
        const text = await phone.locator('#sheet .setup h3 + p').innerText();
        const expected = (custom ? setting : parent + ' / ' + folder) + ' / 待导入';
        try {
          assert.ok(text.includes(expected) && !text.includes('private-folder'), expected + ' missing in ' + text);
          console.log('PASS', lang, expected);
        } catch (e) {
          console.error(e.message);
          failed = true;
        }
        await phone.close();
      }
    } finally {
      if (server.exitCode === null && !server.signalCode) {
        const done = once(server, 'exit');
        server.kill();
        await done;
      }
      rmSync(home,{recursive:true,force:true});
    }
  }
} finally {
  await browser.close();
}
if (failed) process.exitCode = 1;
