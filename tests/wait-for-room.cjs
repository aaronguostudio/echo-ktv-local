// Separate cold startup from a controller's interaction deadlines. Use the
// Mac launcher's 12-second startup window. Preserve visibility of slower boots.
const { setTimeout: sleep } = require('node:timers/promises');
const { performance } = require('node:perf_hooks');

module.exports = async function waitForRoom(child, base, warnAfter) {
  const start = performance.now();
  const budget = 12000;
  let last = 'no response';
  while (performance.now() - start < budget) {
    if (child.exitCode !== null || child.signalCode !== null) {
      throw Error('Test service stopped before startup, exit ' + (child.exitCode ?? child.signalCode));
    }
    const remaining = Math.max(1, Math.floor(budget - (performance.now() - start)));
    try {
      const response = await fetch(base + '/api/state', {
        signal: AbortSignal.timeout(Math.min(1000, remaining)),
      });
      if (!response.ok) throw Error('HTTP ' + response.status);
      const state = await response.json();
      if (!Array.isArray(state.queue)) throw Error('unexpected state');
      const elapsed = Math.round(performance.now() - start);
      if (elapsed > budget) break;
      console.log('Test room ready in ' + elapsed + ' ms' + (elapsed > warnAfter ? ' (slow start)' : ''));
      return;
    } catch (error) {
      last = error.cause?.code || error.message;
    }
    await sleep(90);
  }
  throw Error('Test service not ready after ' + budget + ' ms (' + last + ')');
};
