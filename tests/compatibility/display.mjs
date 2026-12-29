// Faults: following an incompatible server, loss of polling on disconnect or double skipping.
import assert from 'node:assert/strict';
import { chromium } from 'playwright';

const base = 'http://127.0.0.1:' + Number(process.argv[2]);
const state = async () => (await fetch(base + '/api/state')).json();
const browser = await chromium.launch({
  channel: 'chrome', args: ['--mute-audio', '--autoplay-policy=no-user-gesture-required'],
});
try {
  const page = await browser.newPage();
  page.setDefaultTimeout(7000);
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  let signals = 0;
  page.on('websocket', socket => socket.on('framereceived', frame => {
    if (frame.payload === 'changed') signals++;
  }));
  await page.addInitScript(() => {
    window.WebSocket = class extends WebSocket {
      constructor(...args) {
        super(...args);
        window.lastConnection = this;
      }
    };
  });
  const playing = () => page.waitForFunction(() => {
    const v = document.querySelector('video');
    return v && !v.paused && v.currentTime > .15;
  });
  const sendKey = key => page.evaluate(k => document.body.dispatchEvent(
    new KeyboardEvent('keydown', {key: k, bubbles: true})), key);
  await page.goto(base + '/tv');
  await playing();
  await page.waitForFunction(() => window.lastConnection?.readyState === 1);
  const first = (await state()).current;
  assert.equal(first.id, 'echo0000000');
  const initial = signals;
  await sendKey('MediaPlayPause');
  await page.waitForFunction(() => document.querySelector('video').paused);
  assert.equal((await state()).paused, true);
  assert.ok(signals > initial, 'missing pause notification');
  await page.evaluate(() => new Promise(resolve => {
    window.lastConnection.addEventListener('close', resolve, {once: true});
    window.lastConnection.close();
  }));
  const before = signals;
  // A separate controller cannot call the display's sync() after sending this command.
  const result = await fetch(base + '/api/command', {
    method: 'POST', headers: {'Content-Type': 'application/json'},
    body: JSON.stringify({action: 'pause', key: first.key, value: false}),
  });
  assert.equal(result.status, 200);
  await playing();
  assert.equal(signals, before, 'resume must work through polling alone');
  await page.waitForFunction(() => window.lastConnection.readyState === 1);
  await sendKey('MediaTrackNext');
  await page.waitForFunction(() => document.querySelector('video').currentSrc.includes('/echo0000001/'));
  await playing();
  const now = await state();
  assert.deepEqual([now.current.id, now.next.id], ['echo0000001', 'echo0000002']);
  assert.ok(signals > before, 'missing notification after reconnection');
  assert.deepEqual(errors, []);
  console.log('PASS media keys, disconnect, remote resume by polling, reconnect and single skip');

  // Keep the real primary playing. Only replace discovery on a second display.
  const info = await (await fetch(base + '/api/capabilities')).json();
  for (const [reason, data] of [
    ['legacy 404', null],
    ['disabled', {...info, capabilities: {...info.capabilities, websocket: false}}],
    ['different product', {...info, product: 'Other'}],
    ['future version', {...info, protocol: '2.0'}],
    ['malformed version', {...info, protocol: '1.broken'}],
    ['non-boolean flag', {...info, capabilities: {...info.capabilities, websocket: 'true'}}],
  ]) {
    const other = await browser.newPage();
    other.setDefaultTimeout(5000);
    let sockets = 0;
    other.on('websocket', () => sockets++);
    await other.route('**/api/capabilities', route => route.fulfill(
      data ? {json: data} : {status: 404, body: 'Unknown endpoint'}));
    const discovered = other.waitForResponse('**/api/capabilities');
    await other.goto(base + '/tv');
    await discovered;
    for (let i = 0; i < 2; i++) {
      const reply = await other.waitForResponse('**/api/screen');
      assert.equal((await reply.json()).master, false);
    }
    assert.equal(sockets, 0, reason + ' must keep polling without a socket');
    await other.close();
  }
  assert.equal((await state()).current.key, now.current.key);
  console.log('PASS secondary screen kept polling on missing, disabled or incompatible discovery');
} finally {
  await browser.close();
}
