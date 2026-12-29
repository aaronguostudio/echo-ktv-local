'use strict';
// WebKit rejects new fetches from the outgoing document before pagehide.
// Keep polling independent for each tab, including a restored history entry.
let pausePollsUntil = 0;
window.addEventListener('beforeunload', () => {
  // A cancelled navigation may never send pagehide or pageshow. Bound the pause
  // to the room startup window on browsers without navigateerror.
  pausePollsUntil = performance.now() + 12000;
});
window.addEventListener('pagehide', () => {
  pausePollsUntil = Infinity;
});
function resumeRoomPolls() {
  pausePollsUntil = 0;
}
window.addEventListener('pageshow', resumeRoomPolls);
window.navigation?.addEventListener('navigateerror', resumeRoomPolls);

const $ = (id) => document.getElementById(id);
// Use the server's advertised address. A LAN room can also be opened on the host itself.
const localDisplay = (address) => ['localhost', '127.0.0.1', '[::1]'].includes(new URL(address).hostname);
const html = (x) =>
  String(x == null ? '' : x).replace(
    /[&<>"']/g,
    (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c],
  );
function icon(name, fill = false) {
  return (
    '<svg aria-hidden="true" class="icon"' +
    (fill ? ' style="fill:currentColor"' : '') +
    '><use href="/static/icons.svg#' +
    name +
    '" xlink:href="/static/icons.svg#' +
    name +
    '"/></svg>'
  );
}
function clock(t) {
  const s = Math.floor(Math.max(0, t || 0));
  return Math.floor(s / 60) + ':' + String(s % 60).padStart(2, '0');
}
function storageNotice(offline) {
  const panel = $('storage-notice');
  if (!!panel === offline) return;
  // The TV puts #stage in fullscreen. Anything outside it would be invisible.
  const parent = $('stage') || document.body;
  if (!offline) {
    for (const child of parent.querySelectorAll('[data-storage-inert]')) {
      child.removeAttribute('inert');
      child.removeAttribute('data-storage-inert');
    }
    panel.remove();
    return;
  }
  const notice = document.createElement('section');
  notice.id = 'storage-notice';
  notice.setAttribute('role', 'status');
  notice.setAttribute('aria-live', 'polite');
  notice.innerHTML =
    icon('hard-drive') +
    '<strong>' +
    html(ui('请接回原来的曲库硬盘')) +
    '</strong>' +
    '<span>' +
    html(ui('已保留队列和进度，接回后会自动恢复。')) +
    '</span>';
  for (const child of parent.children) {
    if (!child.hasAttribute('inert')) {
      child.setAttribute('data-storage-inert', '');
      child.setAttribute('inert', '');
    }
  }
  parent.appendChild(notice);
}
async function api(url, body, timeout = 6500) {
  const init = { cache: 'no-store' };
  if (body) {
    init.method = 'POST';
    init.body = JSON.stringify(body);
    init.headers = { 'Content-Type': 'application/json' };
  }
  const ctrl = typeof AbortController === 'function' ? new AbortController() : null;
  if (ctrl) init.signal = ctrl.signal;
  const timer = setTimeout(() => {
    if (ctrl) ctrl.abort();
  }, timeout);
  try {
    const r = await fetch('/api/' + url, init);
    const data = await r.json();
    if (!r.ok)
      throw Object.assign(new Error(ui(data.error) || ui('操作失败，请再试一次')), {
        code: r.status,
        reason: data.code,
      });
    return data;
  } catch (e) {
    if (e.code && e.name === 'Error') throw e;
    throw new Error(ui('没有连上房间，正在重试'));
  } finally {
    clearTimeout(timer);
  }
}
