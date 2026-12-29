// Exercise the published directory under a project subpath, without a running KTV host.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');

const root = path.resolve(__dirname, '../docs');
const base = 'http://127.0.0.1:21038/echo-ktv-local/';
const failures = [];

async function check(browser, width, lang) {
  const phone = width < 600;
  const page = await browser.newPage({ viewport: { width, height: phone ? 844 : 850 } });
  page.setDefaultTimeout(8000);
  page.on('pageerror', (e) => failures.push(e.message));
  // Only supply real files from docs/. Catch API calls, external requests and broken paths.
  await page.route('**/*', (route) => {
    const request = route.request();
    const url = new URL(request.url());
    const file = path.resolve(root, url.pathname.slice('/echo-ktv-local/'.length) || 'index.html');
    if (
      request.method() !== 'GET' ||
      !url.href.startsWith(base) ||
      !file.startsWith(root + path.sep) ||
      !fs.existsSync(file)
    ) {
      failures.push(request.url());
      return route.abort();
    }
    return route.fulfill({ path: file });
  });
  await page.goto(base + '?lang=' + lang);
  const audio = page.locator('audio');
  const play = page.locator('#play');
  const line = page.locator('#line');
  await page.locator('html[lang="' + (lang === 'zh' ? 'zh-CN' : 'en') + '"]').waitFor();
  assert.equal(await audio.evaluate((a) => a.paused), true, 'no autoplay');
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
  await play.click();
  await page.waitForFunction(() => document.querySelector('audio').currentTime > 0.15);
  await play.click();
  assert.ok(await audio.evaluate((a) => a.paused && Math.abs(a.duration - 36) < 0.15));
  // A reversed or stuck seek must not pass on a timer.
  const seek = page.locator('#seek');
  for (const [time, expected] of [
    [22, 'Meet me in the city lights'],
    [6, '窗外的灯火亮起来'],
  ]) {
    await seek.fill(String(time));
    await page.waitForFunction((t) => Math.abs(document.querySelector('audio').currentTime - t) < 0.1, time);
    await line.filter({ hasText: expected }).waitFor();
    assert.ok(await audio.evaluate((a) => a.paused));
  }
  await page.locator('#language').click();
  assert.equal(await page.locator('html').getAttribute('lang'), lang === 'zh' ? 'en' : 'zh-CN');
  assert.ok(await audio.evaluate((a) => a.paused && Math.abs(a.currentTime - 6) < 0.1));
  await page.locator('#lines button').nth(5).click();
  await line.filter({ hasText: 'Keep the beat and hold it tight' }).waitFor();
  assert.ok(await audio.evaluate((a) => Math.abs(a.currentTime - 24) < 1));
  await page.locator('#restart').click();
  await page.waitForFunction(() => document.querySelector('audio').currentTime < 1);
  const shots = page.locator('#gallery button');
  assert.ok((await shots.count()) >= 5);
  await shots.first().click();
  await page.locator('dialog[open] img').waitFor();
  await page.waitForFunction(() => document.querySelector('dialog img').naturalWidth > 300);
  await page.keyboard.press('Escape');
  assert.equal(await page.locator('dialog[open]').count(), 0);
  assert.deepEqual(failures, []);
  await page.close();
}
(async () => {
  assert.ok(fs.existsSync(path.join(root, 'index.html')), 'missing static demo');
  const browser = await chromium.launch({ channel: 'chrome', args: ['--mute-audio'] });
  try {
    await check(browser, 390, 'zh');
    await check(browser, 1366, 'en');
    console.log(
      'PASS standalone demo, local audio, bidirectional seek, language, gallery and offline assets',
    );
  } finally {
    await browser.close();
  }
})().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
