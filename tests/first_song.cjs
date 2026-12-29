// Empty home, two real pages and local playback. No household files or remote player.
const { chromium, webkit } = require('playwright');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawn } = require('node:child_process');
const { once } = require('node:events');
const { setTimeout: sleep } = require('node:timers/promises');
const root = fs.mkdtempSync(path.join(os.tmpdir(), 'echo-first-'));
const data = path.join(root, 'data'),
  media = path.join(root, 'media');
const port = Number(process.env.ECHO_TEST_PORT || 18895);
assert.ok(port > 18000 && port < 23000);
const base = 'http://127.0.0.1:' + port;
const web = process.env.ECHO_BROWSER === 'webkit';
const out = process.env.ECHO_TEST_OUT;
const errors = [],
  requests = [];
let browser, server;
const state = async () => (await fetch(base + '/api/state')).json();
async function start(expectMissing = false) {
  assert.equal(
    await state()
      .then(() => true)
      .catch(() => false),
    false,
    'test port busy',
  );
  // Test the actual documented launcher and its data overrides in the extracted package.
  const args = ['start.sh', '--local', '--data', data, '--media', media, '--port', String(port)];
  const env = {
    ...process.env,
    ECHO_DATA: data,
    ECHO_MEDIA: media,
    ECHO_PORT: String(port),
    ECHO_LIBRARY: '0',
  };
  server = spawn('sh', args, {
    stdio: expectMissing ? 'pipe' : 'inherit',
    env,
  });
  if (expectMissing) {
    let output = '';
    server.stdout.on('data', (chunk) => (output += chunk));
    server.stderr.on('data', (chunk) => (output += chunk));
    await until(() => server.exitCode !== null || fs.existsSync(media), 'no startup diagnosis');
    assert.equal(fs.existsSync(media), false, 'launcher created a shadow library');
    await until(() => /ECHO_(RUST_)?MEDIA/.test(output), 'no reconnect instructions');
    assert.ok(server.exitCode > 0);
    assert.doesNotMatch(output, /Echo  http|Traceback/);
    return;
  }
  await require('./wait-for-room.cjs')(server, base, 15000);
}
async function stop() {
  if (server && server.exitCode === null && !server.signalCode) {
    const closed = once(server, 'exit');
    server.kill();
    await closed;
  }
}
async function shot(page, name) {
  if (!out) return;
  fs.mkdirSync(out, { recursive: true });
  await page.screenshot({ path: path.join(out, name + '.png') });
}
async function until(fn, problem, timeout = 20000) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    if (await fn()) return;
    await sleep(80);
  }
  throw new Error(problem);
}
async function main() {
  await start();
  browser = web
    ? await webkit.launch({ headless: true, executablePath: process.env.ECHO_WEBKIT })
    : await chromium.launch({ headless: true, channel: 'chrome', args: ['--mute-audio'] });
  const phone = await browser.newPage({
    viewport: { width: 390, height: 844 },
    isMobile: true,
    hasTouch: true,
  });
  const tv = await browser.newPage({ viewport: { width: 1280, height: 720 } });
  if (web) {
    await tv.addInitScript(() => {
      document.addEventListener(
        'loadstart',
        (e) => {
          if (e.target instanceof HTMLMediaElement) e.target.muted = true;
        },
        true,
      );
    });
  }
  for (const page of [phone, tv]) {
    page.setDefaultTimeout(15000);
    page.on('pageerror', (e) => errors.push(e.message));
    await page.route('**/*', (route) => {
      const url = new URL(route.request().url());
      if (url.origin === base) return route.continue();
      requests.push(url.origin);
      return route.abort();
    });
  }
  await phone.goto(base);
  await phone.locator('[data-do=open-song]').first().waitFor();
  // Turning off the optional collection must leave both local entry points in place.
  const noCollection = async (route) => {
    const response = await route.fetch();
    const data = await response.json();
    await route.fulfill({ response, json: { ...data, openSongs: [] } });
  };
  await phone.route('**/api/library', noCollection);
  await phone.reload();
  await phone
    .locator('#view')
    .filter({ hasText: /灯火亮起来|还没有本地歌曲/ })
    .waitFor();
  const controls = await phone.locator('#view [data-do]').evaluateAll((nodes) =>
    nodes
      .filter((n) => n.getClientRects().length)
      .map((n) => n.dataset.do)
      .filter((name) => ['practice', 'storage', 'open-song'].includes(name))
      .sort(),
  );
  assert.deepEqual(controls, ['practice', 'storage'], 'missing local actions without optional catalog');
  await phone.unroute('**/api/library', noCollection);
  // A fresh visit must not restore Chrome's scroll anchor from the shorter fixture.
  await phone.goto('about:blank');
  await phone.goto(base);
  await phone.locator('[data-do=open-song]').first().waitFor();
  await tv.goto(base + '/tv');
  await tv.locator('#address').filter({ hasText: base }).waitFor();
  // Fault: the sticky header hides the practice title on the first visit.
  const titleVisible = await phone.evaluate(() => {
    const title = document.querySelector('.practice h2').getBoundingClientRect();
    const header = document.querySelector('#header').getBoundingClientRect();
    return title.top >= header.bottom && title.bottom <= innerHeight;
  });
  assert.ok(titleVisible, 'practice title is hidden behind the header');
  await shot(phone, 'first-phone');
  await shot(tv, 'first-display');
  await phone.locator('#room').click();
  await phone.locator('#sheet a[href="/tv"]').waitFor();
  await shot(phone, 'connect-local');
  assert.equal(
    await phone.locator('#sheet img[src="/qr.png"]:visible').count(),
    0,
    'loopback QR cannot connect another device',
  );
  assert.equal(
    await tv.locator('img[src="/qr.png"]:visible').count(),
    0,
    'display invites guests to loopback',
  );
  await phone.locator('#sheet [data-do=close]').first().click();
  const practiceSelector = '[data-do=practice]';
  const button = phone.locator(practiceSelector);
  assert.equal(await button.count(), 1, 'missing offline practice action');
  for (const width of [320, 390, 768, 1280]) {
    await phone.setViewportSize({ width, height: width >= 768 ? 820 : 844 });
    // Mobile Chromium expands innerWidth to fit an overflowing document.
    await phone.waitForFunction((w) => document.documentElement.clientWidth === w, width);
    await button.waitFor();
    // The display can connect while resizing. That replaces the view's nodes.
    // Read the current button and the viewport in the same browser task.
    const b = await phone.evaluate((selector) => {
      const el = document.querySelector(selector);
      const { x, y, height, width } = el.getBoundingClientRect();
      return {
        x,
        y,
        height,
        width,
        visible: getComputedStyle(el).visibility === 'visible',
        overflow: document.documentElement.scrollWidth > document.documentElement.clientWidth,
      };
    }, practiceSelector);
    assert.equal(b.overflow, false, 'overflow ' + width);
    assert.equal(b.visible, true, 'invisible practice button ' + width);
    assert.ok(
      b.height >= 44 &&
        b.width >= 44 &&
        b.x >= 0 &&
        b.x + b.width <= width + 1 &&
        b.y >= 0 &&
        b.y + b.height < 750,
      'reachable practice button ' + width,
    );
    if (width === 1280) await shot(phone, 'first-desktop');
  }
  await phone.setViewportSize({ width: 390, height: 844 });
  await phone.waitForFunction(() => document.documentElement.clientWidth === 390);
  await tv.locator('#fullscreen').click();
  await phone.locator('#room').filter({ hasText: '本机已连接' }).waitFor();
  await button.tap();
  // First launch includes composition and encoding. Playback commands keep the shorter deadline.
  await until(
    async () => (await state()).current?.title === '灯火亮起来',
    'sample never entered the room',
    60000,
  );
  await tv.waitForFunction(
    () => document.querySelector('video').videoWidth && document.querySelector('video').currentTime > 4.35,
  );
  const now = (await state()).current;
  assert.equal(now.kind, '伴奏');
  assert.equal(await tv.locator('#city-lights:visible').count(), 1, 'a blank TV backdrop for practice');
  assert.ok(await tv.locator('#city-lights').evaluate((img) => img.naturalWidth > 0));
  await tv.locator('#line').filter({ hasText: '灯火' }).waitFor();
  assert.ok((await tv.locator('#coming').isVisible()) && (await tv.locator('#coming').innerText()).trim());
  await shot(tv, 'sing');
  const pause = phone.locator('#mini [data-do=pause]').first();
  await pause.tap();
  await until(async () => (await state()).paused, 'pause lost');
  await tv.waitForFunction(() => document.querySelector('video').paused);
  // Seek while paused. Natural playback must not be enough to pass either check.
  await phone.locator('#bottom [href="#control"]').tap();
  const selector = '#view input[data-role=seek]';
  await phone.locator(selector).waitFor();
  const seeks = [];
  phone.on('request', (r) => {
    if (r.url() === base + '/api/command' && r.method() === 'POST' && r.postDataJSON().action === 'seek') {
      seeks.push(r.postDataJSON().value);
    }
  });
  // Recorded WebKit event order. A system cancellation and a native slider takeover
  // both cancel the pointer, but only the latter ends with the user's finger lifting.
  async function touchSequence(cancelled) {
    await phone.evaluate(
      ({ selector, cancelled }) => {
        const range = document.querySelector(selector);
        const emit = (name) => range.dispatchEvent(new Event(name, { bubbles: true }));
        const pointer = (name) =>
          range.dispatchEvent(new PointerEvent(name, { pointerType: 'touch', bubbles: true }));
        pointer('pointerdown');
        emit('touchstart');
        range.value = cancelled ? 30 : 15;
        emit('input');
        pointer('pointercancel');
        if (cancelled) emit('touchcancel');
        else {
          pointer('pointerup');
          emit('touchend');
        }
      },
      { selector, cancelled },
    );
  }
  const before = await state();
  await touchSequence(true);
  const restored = Number(await phone.locator(selector).inputValue());
  assert.ok(Math.abs(restored - before.pos) < 0.15, 'cancelled touch left the slider at a false time');
  await touchSequence(false);
  await until(async () => (await state()).pos === 15, 'WebKit lost the selected time after pointercancel');
  assert.deepEqual(seeks, [15], 'system cancel must not seek, touch end commits once');
  assert.equal((await state()).current.id, before.current.id);
  async function seekTo(fraction) {
    await phone.locator(selector).waitFor();
    // The polling loop can replace the control after every command.
    const bar = await phone.evaluate((s) => {
      const input = document.querySelector(s);
      input.scrollIntoView({ block: 'center', behavior: 'instant' });
      return input.getBoundingClientRect().toJSON();
    }, selector);
    await phone.touchscreen.tap(bar.x + fraction * bar.width, bar.y + bar.height / 2);
  }
  await seekTo(0.61);
  await tv.waitForFunction(() => {
    const t = document.querySelector('video').currentTime;
    return t >= 20 && t < 24 && document.querySelector('#line').innerText.includes('city lights');
  });
  assert.match(await tv.locator('#coming').innerText(), /Keep the beat/);
  await shot(tv, 'sing-en');
  await seekTo(0.28);
  await tv.waitForFunction(() => {
    const t = document.querySelector('video').currentTime;
    return t >= 8 && t < 12 && document.querySelector('#line').innerText.includes('晚风');
  });
  assert.equal(seeks.length, 3, 'each real slider tap must cause exactly one seek');
  assert.ok(seeks[1] >= 20 && seeks[1] < 24 && seeks[2] >= 8 && seeks[2] < 12);
  assert.equal((await state()).paused, true);
  // A swapped mount must not serve another song, reset progress or lose the pending seek.
  const frozen = await state();
  const parked = path.join(root, 'removed');
  fs.renameSync(media, parked);
  const notice = '请接回原来的曲库硬盘';
  for (const page of [phone, tv]) await page.getByText(notice, { exact: true }).waitFor();
  await shot(phone, 'disk-away-phone');
  await shot(tv, 'disk-away-tv');
  assert.ok(
    await tv
      .locator('video')
      .first()
      .evaluate((video) => video.paused),
  );
  fs.mkdirSync(media);
  assert.equal((await fetch(base + '/api/state')).status, 503);
  assert.deepEqual(fs.readdirSync(media), []);
  fs.renameSync(media, path.join(root, 'wrong'));
  fs.renameSync(parked, media);
  for (const page of [phone, tv]) await page.getByText(notice, { exact: true }).waitFor({ state: 'hidden' });
  await tv.waitForFunction((pos) => {
    const v = document.querySelector('video');
    return (
      v.paused &&
      Math.abs(v.currentTime - pos) < 0.25 &&
      document.querySelector('#line').innerText.includes('晚风')
    );
  }, frozen.pos);
  assert.equal((await state()).current.key, frozen.current.key);
  assert.equal((await state()).paused, true);
  await shot(tv, 'disk-back-tv');
  await phone.locator('#bottom [href="#home"]').tap();
  await pause.tap();
  await until(async () => !(await state()).paused, 'resume lost');
  await tv.waitForFunction(() => !document.querySelector('video').paused);
  await phone.locator('#mini [data-do=skip]').first().click();
  await until(async () => !(await state()).current, 'skip lost');
  await tv.locator('#city-lights').waitFor({ state: 'hidden' });
  await phone.goto('about:blank');
  await tv.goto('about:blank');
  await stop();
  fs.renameSync(media, parked);
  await start(true);
  fs.renameSync(parked, media);
  await start();
  await phone.goto(base);
  await tv.goto(base + '/tv');
  await tv.locator('#fullscreen').click();
  await phone.locator('#bottom [href="#library"]').click();
  const replay = phone.locator('#view [data-do="add"]').first();
  await replay.click();
  await tv.waitForFunction((id) => {
    const v = document.querySelector('video');
    return v.src.includes(id + '/instrumental') && v.currentTime > 0.25;
  }, now.id);
  assert.equal((await state()).current.id, now.id);
  assert.deepEqual((await state()).queue, []);
  // Advertise a LAN server to the same browser. No packets leave this test room.
  const lan = async (route) => {
    const response = await route.fetch();
    const data = await response.json();
    await route.fulfill({ response, json: { ...data, base: 'http://echo.local:18895' } });
  };
  await phone.locator('#mini [data-do=skip]').first().click();
  await until(async () => !(await state()).current, 'replay did not release the display');
  await phone.route('**/api/library', lan);
  await tv.route('**/api/library', lan);
  await tv.reload();
  await tv.locator('#address').filter({ hasText: 'http://echo.local:18895' }).waitFor();
  const qr = tv.locator('.pair img[src="/qr.png"]');
  assert.ok(await qr.isVisible(), 'LAN guests need a QR on the TV');
  await qr.evaluate((img) => img.decode());
  await phone.reload();
  await phone.locator('#view .song').first().waitFor();
  await phone.locator('#room').click();
  await phone.locator('#sheet img[src="/qr.png"]').waitFor();
  assert.ok((await phone.locator('#sheet').innerText()).includes('http://echo.local:18895/tv'));
  await Promise.all([phone.goto('about:blank'), tv.goto('about:blank')]);
  assert.deepEqual(requests, []);
  assert.deepEqual(errors, []);
}
main()
  .finally(async () => {
    try {
      await browser?.close();
    } finally {
      await stop();
      fs.rmSync(root, { recursive: true, force: true });
    }
  })
  .then(() => {
    console.log(
      'PASS first song, local-only pairing, 4 widths, bilingual seek, drive swap and recovery, missing-drive startup, offline restart and replay',
    );
  })
  .catch((e) => {
    console.error(e);
    process.exitCode = 1;
  });
