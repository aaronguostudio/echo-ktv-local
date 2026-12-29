// An invalidation carries no state. Only /api/screen can choose the master and supply a revision.
// Keep the original heartbeat for progress, expiry and recovery when the socket disappears.
(async () => {
  if (typeof WebSocket === 'undefined') return;
  let pending = false, timer = 0, retry = 1000;
  function refresh() {
    if (!pending) return;
    if (busy) {
      clearTimeout(timer);
      timer = setTimeout(refresh, 10);
      return;
    }
    pending = false;
    sync();
  }
  function connect() {
    const ws = new WebSocket((location.protocol === 'https:' ? 'wss://' : 'ws://') + location.host + '/events');
    ws.onopen = () => { retry = 1000; };
    ws.onmessage = (event) => {
      if (event.data === 'changed') { pending = true; refresh(); }
    };
    ws.onclose = () => {
      setTimeout(connect, retry);
      retry = Math.min(30000, retry * 2);
    };
  }
  // Discovery is optional. Older servers and unknown protocol versions keep polling.
  try {
    const info = await api('capabilities', null, 2800);
    if (info.product === 'Echo KTV' &&
        typeof info.protocol === 'string' && /^1\.[0-9]+$/.test(info.protocol) &&
        info.capabilities?.websocket === true) connect();
  } catch {
    // Leave playback and the original heartbeat alone.
  }
})();
