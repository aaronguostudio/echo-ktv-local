// Exercise the real display with a virtual clock. Count requests, not timer registrations.
const assert = require('node:assert/strict');
const path = require('node:path');
const { chromium } = require('playwright');

async function check(browser) {
  const page = await browser.newPage();
  const base = 'http://127.0.0.1:21966';
  const start = new Date('2026-01-01T00:00:00Z');
  await page.clock.install({ time: start });
  await page.clock.pauseAt(new Date(start.getTime() + 10000));
  await page.route('**/*', (route) => {
    const url = new URL(route.request().url());
    if (url.origin !== base || !url.pathname.startsWith('/static/')) return route.abort();
    return route.fulfill({ path: path.join(__dirname, '../static', path.basename(url.pathname)) });
  });
  await page.addInitScript(() => {
    window.polls = [];
    window.mode = 'idle';
    const current = { id: 'practice', key: 'one', title: 'Test', artist: 'Echo' };
    window.fetch = async (url) => {
      if (url === '/api/library') return Response.json({ base: location.origin });
      if (url !== '/api/screen') throw Error('Unexpected request ' + url);
      window.polls.push(performance.now());
      if (window.mode === 'offline') throw Error('Disconnected');
      return Response.json({
        master: window.mode !== 'secondary',
        current: ['playing', 'paused'].includes(window.mode) ? current : null,
        paused: window.mode === 'paused',
        seq: 1,
        volume: 0.5,
      });
    };
  });
  await page.goto(base + '/static/tv.html');
  const failures = [];
  // Allow one old-period poll to learn each change, then check every gap.
  for (const mode of ['idle', 'playing', 'paused', 'offline', 'playing', 'secondary', 'playing', 'idle']) {
    await page.evaluate((state) => (window.mode = state), mode);
    await page.clock.runFor(375);
    await page.evaluate(() => (window.polls = []));
    await page.clock.runFor(1500);
    const times = await page.evaluate(() => window.polls);
    const period = mode === 'playing' || mode === 'paused' ? 125 : 375;
    if (times.length !== 1500 / period || times.some((t, i) => i && t - times[i - 1] !== period))
      failures.push({ mode, expectedPeriod: period, times });
  }
  assert.deepEqual(failures, [], 'wrong TV heartbeat cadence');
  console.log('PASS display polling during playback, pause, disconnect, takeover and return to idle');
}

(async () => {
  const browser = await chromium.launch({ channel: 'chrome', args: ['--mute-audio'] });
  try {
    await check(browser);
  } finally {
    await browser.close();
  }
})().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
