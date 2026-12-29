// Use a real recording with names identical to UI messages. A text-replacement
// pass over the document would translate the song, artist or lyric by mistake.
const { chromium, webkit } = require('playwright');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { once } = require('node:events');
const { spawn, execFileSync } = require('node:child_process');
const root = fs.mkdtempSync(path.join(os.tmpdir(), 'echo-languages-'));
const port = Number(process.env.ECHO_TEST_PORT || 18928);
const base = 'http://127.0.0.1:' + port;
const state = async () => (await fetch(base + '/api/state')).json();
const errors = [];
let app, browser;
const out = process.env.ECHO_TEST_OUT;
const action = (page, name) => page.getByRole('button', { name, exact: true });
const waitText = (page, selector, hasText) => page.locator(selector).filter({ hasText }).first().waitFor();

async function capture(page, name) {
  await page.evaluate(() => document.fonts.ready);
  const overflow = await page.evaluate(() => {
    const bad = [];
    if (document.documentElement.scrollWidth > document.documentElement.clientWidth) bad.push('page');
    for (const el of document.querySelectorAll(
      '#bottom a, .practice button, .room, .quick button, .line-kind button, [data-language]',
    )) {
      if (
        el.getClientRects().length &&
        (el.scrollWidth > el.clientWidth + 1 || el.scrollHeight > el.clientHeight + 1)
      )
        bad.push(el.innerText);
    }
    return bad;
  });
  assert.deepEqual(overflow, [], 'clipped controls on ' + name + ': ' + overflow);
  if (!out) return;
  fs.mkdirSync(out, { recursive: true });
  await page.screenshot({ path: path.join(out, name + '.png'), animations: 'disabled' });
}

async function start() {
  assert.ok(port > 18000 && port < 23000);
  assert.equal(
    await state()
      .then(() => true)
      .catch(() => false),
    false,
    'test port busy',
  );
  const data = path.join(root, 'state'),
    media = path.join(root, 'library');
  const inbox = path.join(media, '待导入');
  fs.mkdirSync(inbox, { recursive: true });
  const stem = path.join(inbox, '收藏 - 暂停 [backing]');
  execFileSync('ffmpeg', [
    '-nostdin',
    '-v',
    'error',
    '-f',
    'lavfi',
    '-i',
    'sine=frequency=311:duration=60',
    stem + '.wav',
  ]);
  fs.writeFileSync(
    stem + '.lrc',
    '[00:00.00]切歌\n[00:25.00]下一首\n[00:35.00]Play again\n[00:45.00]最后一句\n',
  );
  const standalone = fs.existsSync('start.sh');
  const args = standalone
    ? ['start.sh', '--local']
    : ['-B', 'home.py', '--local', '--data', data, '--media', media, '--port', String(port)];
  app = spawn(standalone ? 'sh' : '.venv/bin/python', args, {
    stdio: 'inherit',
    env: {
      ...process.env,
      ECHO_CORE: '1',
      ECHO_LIBRARY: '0',
      ECHO_YOUTUBE: '0',
      ECHO_BILIBILI: '0',
      ECHO_DATA: data,
      ECHO_MEDIA: media,
      ECHO_PORT: String(port),
    },
  });
  await require('./wait-for-room.cjs')(app, base, 12000);
}

async function watch(page) {
  page.setDefaultTimeout(18000);
  page.on('pageerror', (e) => errors.push(e.name + ' ' + e.message));
  let loaded = false;
  await page.route('**/*', (route) => {
    const request = route.request();
    const url = new URL(request.url());
    if (url.origin !== base) {
      errors.push(url.origin);
      return route.abort();
    }
    // A slow reload used to let the departing page poll during navigation.
    // Hold the next document past both poll intervals, leaving the APIs live.
    if (request.isNavigationRequest() && request.frame() === page.mainFrame()) {
      if (loaded) return new Promise((resolve) => setTimeout(resolve, 1700)).then(() => route.continue());
      loaded = true;
    }
    return route.continue();
  });
}

async function language(page, target, keyboard = false) {
  // Reloading a display releases fullscreen and the browser's playback grant.
  const original = await page.evaluateHandle(() => document);
  const toggle = action(page, target === 'en' ? 'English' : '简体中文');
  assert.equal(await toggle.count(), 1, 'missing language switch on ' + page.url());
  if (keyboard) await toggle.press('Enter');
  else await toggle.click();
  await page.locator('html[lang="' + target + '"]').waitFor({ state: 'attached' });
  // Observe the page itself. A timestamp comparison cannot identify a document.
  const retained = await original.evaluate((node) => node === document).catch(() => false);
  await original.dispose();
  assert.ok(retained, 'language switch replaced the document at ' + page.url());
}

async function main() {
  await start();
  browser =
    process.env.ECHO_BROWSER === 'webkit'
      ? await webkit.launch({ headless: true, executablePath: process.env.ECHO_WEBKIT })
      : await chromium.launch({ channel: 'chrome', headless: true, args: ['--mute-audio'] });
  const context = await browser.newContext({
    viewport: { width: 390, height: 844 },
    isMobile: true,
    hasTouch: true,
  });
  const phone = await context.newPage();
  const tv = await context.newPage();
  await tv.setViewportSize({ width: 1280, height: 720 });
  await tv.addInitScript(() =>
    document.addEventListener(
      'loadstart',
      (e) => {
        if (e.target instanceof HTMLMediaElement) e.target.muted = true;
      },
      true,
    ),
  );
  const guest = await browser.newPage({ viewport: { width: 390, height: 844 } });
  for (const p of [phone, tv, guest]) await watch(p);
  await phone.goto(base);
  await tv.goto(base + '/tv');
  await waitText(phone, '.practice', '试唱 36 秒');
  await waitText(tv, '#address', base);
  // A phone and display can share storage. One selection must not silently set the other.
  await language(phone, 'en');
  await action(phone, 'Try 36 seconds').waitFor();
  assert.equal(await phone.locator('#query').getAttribute('aria-label'), 'Search songs or artists');
  await tv.reload();
  await waitText(tv, '.pair b', '回到点歌页');
  await language(tv, 'en', true);
  await waitText(tv, '.pair b', 'Choose a song');
  await capture(tv, 'en-display');
  await tv.locator('#fullscreen').click();
  for (const width of [320, 390, 768, 1280]) {
    await phone.setViewportSize({ width, height: 844 });
    await phone.waitForFunction((w) => document.documentElement.clientWidth === w, width);
    await capture(phone, 'en-first-' + width);
  }
  await phone.setViewportSize({ width: 390, height: 844 });
  await phone.goto(base);
  await action(phone, 'Import a backing track').click();
  await waitText(phone, '#sheet', '[backing]');
  await waitText(phone, '#incoming .version', '暂停');
  assert.match(await phone.locator('#incoming').innerText(), /收藏/);
  await capture(phone, 'en-import');
  await phone.locator('[data-do=incoming]').first().click();
  await tv.locator('#line').filter({ hasText: '切歌' }).waitFor({ timeout: 90000 });
  await tv.waitForFunction(() => document.querySelector('video').currentTime >= 2);
  await phone.locator('#mini [aria-label=Pause]').tap();
  await tv.waitForFunction(() => document.querySelector('video').paused);
  assert.equal(await tv.locator('#line').innerText(), '切歌');
  assert.equal(await tv.locator('#coming').innerText(), '下一首');
  assert.equal(await tv.locator('[data-language]:visible').count(), 0, 'language button covering the lyrics');
  const previous = await state();
  assert.ok(previous.pos > 1, 'a restart would be invisible at the beginning of the song');
  assert.ok(previous.paused && previous.current.title === '暂停' && previous.current.artist === '收藏');
  await phone.locator('#bottom a[href="#queue"]').click();
  await waitText(phone, '#view', 'Queue');
  await language(phone, 'zh-CN');
  await waitText(phone, '#view', '已点歌曲');
  assert.equal(await tv.locator('html').getAttribute('lang'), 'en');
  await language(phone, 'en');
  await waitText(phone, '#view', 'Paused');
  await capture(phone, 'en-queue');
  const now = await state();
  assert.deepEqual([now.current.key, now.queue, now.paused], [previous.current.key, previous.queue, true]);
  assert.ok(Math.abs(now.pos - previous.pos) < 0.3, 'language switch sought or restarted the song');
  await phone.locator('#bottom a[href="#control"]').tap();
  await action(phone, 'Hide lyrics').waitFor();
  await capture(phone, 'en-controls');
  await phone.locator('#view [data-do=calibrate]').tap();
  await waitText(phone, '#sheet', 'One line');
  assert.match(
    await phone.locator('#sheet .fine').first().innerText(),
    /estimated/i,
    'untranslated timing note',
  );
  assert.equal(
    await phone
      .locator('.phrase-list [data-do=align]')
      .first()
      .innerText()
      .then((t) => t.includes('切歌')),
    true,
  );
  await capture(phone, 'en-timing');
  await phone.locator('#sheet [data-do=close]').click();
  await phone.locator('#view [data-do=feedback]').tap();
  await waitText(phone, '#sheet', 'Wrong artist');
  await capture(phone, 'en-feedback');
  // Storing translated strings instead of protocol keys would break the Chinese journal.
  await action(phone, 'Wrong artist').tap();
  await phone.locator('#issueNote').fill('下一首');
  await action(phone, 'Save report').tap();
  await phone.locator('#sheet').waitFor({ state: 'hidden' });
  const reports = await (await fetch(base + '/api/reports')).json();
  assert.deepEqual(
    reports.items.map(({ category, note }) => [category, note]),
    [['singer', '下一首']],
  );
  await phone.locator('#bottom a[href="#library"]').tap();
  await waitText(phone, '#view', 'Library');
  await capture(phone, 'en-library');
  await phone.locator('#query').fill('暂停');
  await waitText(phone, '#view .song', '暂停');
  assert.equal(await phone.locator('#query').inputValue(), '暂停');
  await capture(phone, 'en-search');
  // A guest in another browser retains Chinese and can still control this song.
  await guest.goto(base);
  await waitText(guest, '#mini', '已暂停');
  assert.equal(await guest.locator('html').getAttribute('lang'), 'zh-CN');
  await guest.locator('#bottom a[href="#library"]').click();
  await guest.locator('#view [data-do=journal]').click();
  await waitText(guest, '.ticket', '歌手不对');
  await waitText(guest, '.ticket', '下一首');
  await guest.locator('#sheet [data-do=close]').click();
  await guest.locator('#mini [aria-label="切歌"]').click();
  await waitText(tv, '#address', base);
  await tv.goto(base + '/tv');
  await waitText(tv, '.pair b', 'Choose a song');
  await language(tv, 'zh-CN', true);
  await waitText(tv, '.pair b', '回到点歌页');
  // Deep links and the switch still work with site storage disabled.
  await guest.addInitScript(() =>
    Object.defineProperty(window, 'localStorage', {
      get() {
        throw new Error('disabled');
      },
    }),
  );
  await guest.goto(base + '/?lang=en#library');
  await waitText(guest, '#view', 'Library');
  await language(guest, 'zh-CN');
  await waitText(guest, '#view', '本地曲库');
  assert.deepEqual(errors, []);
  console.log(
    'PASS independent languages, keyboard and storage fallback, import, paused queue, original metadata and lyrics, four widths',
  );
}

main()
  .finally(async () => {
    try {
      await browser?.close();
    } finally {
      if (app && app.exitCode === null && !app.signalCode) {
        const stop = once(app, 'exit');
        app.kill();
        await stop;
      }
      fs.rmSync(root, { recursive: true, force: true });
    }
  })
  .catch((e) => {
    console.error(e);
    process.exitCode = 1;
  });
