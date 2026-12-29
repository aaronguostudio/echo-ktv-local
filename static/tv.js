'use strict';
const video = $('video'),
  stage = $('stage');
function displayId() {
  const fresh = Date.now().toString(36) + Math.random().toString(36).slice(2);
  try {
    const nav = performance.getEntriesByType('navigation')[0];
    const reload = nav ? nav.type === 'reload' : performance.navigation.type === 1;
    const old = sessionStorage.getItem('echo-display');
    if (reload && old) return old;
    sessionStorage.setItem('echo-display', fresh);
  } catch (e) {}
  return fresh;
}
const screenID = displayId();
let s = null,
  seq = 0,
  key = '',
  url = '',
  leader = false,
  claim = false,
  joining = true,
  lastContact = Date.now(),
  loaded = false,
  needsTap = false,
  ended = false,
  lines = [],
  activeLine = -2,
  currentId = '',
  lyricRequest = 0,
  lyricRetry = 0,
  hintTimer = 0,
  infoTimer = 0,
  pollTimer = 0,
  pollMs = 0,
  lyricMode = '',
  busy = false,
  stalled = 0,
  lastTime = -1,
  retried = false,
  forcedPause = false;
const fmt = (x) => Number(x).toFixed(1);
const isFull = () => !!(document.fullscreenElement || document.webkitFullscreenElement);
function showFull() {
  $('fullscreen').innerHTML =
    icon(isFull() ? 'minimize' : 'maximize') + (isFull() ? ui('退出全屏') : ui('进入全屏'));
  $('fullscreen').hidden = isFull() || !$('prompt').hidden || !!key;
}
function toggleFull() {
  try {
    const result = isFull()
      ? (document.exitFullscreen || document.webkitExitFullscreen).call(document)
      : (stage.requestFullscreen || stage.webkitRequestFullscreen).call(stage);
    if (result && result.catch) result.catch(() => flash(ui('请使用浏览器的全屏功能')));
  } catch (e) {
    flash(ui('请使用浏览器的全屏功能'));
  }
}
document.addEventListener('fullscreenchange', showFull);
document.addEventListener('webkitfullscreenchange', showFull);
$('fullscreen').onclick = toggleFull;
showFull();
function flash(text, persist) {
  clearTimeout(hintTimer);
  $('hint').textContent = text;
  $('hint').hidden = !text;
  $('hint').style.opacity = '1';
  if (!persist)
    hintTimer = setTimeout(() => {
      $('hint').style.opacity = '0';
    }, 1700);
}
function ask(reason, text) {
  $('reason').textContent = reason;
  $('accept').textContent = text;
  $('prompt').hidden = false;
  $('accept').focus();
  showFull();
}
function hideAsk() {
  $('prompt').hidden = true;
  showFull();
}
async function play() {
  if (!leader || !s || s.paused || ended || !key || !url || forcedPause) return;
  const old = url;
  try {
    await video.play();
    if (url === old) {
      needsTap = false;
      hideAsk();
    }
  } catch (e) {
    if (old !== url || e.name === 'AbortError' || !leader) return;
    needsTap = true;
    ask(
      e.name === 'NotAllowedError' ? ui('按一下确认键，开启电视声音') : ui('播放中断，请重新加载'),
      ui('继续播放'),
    );
  }
}
function setHead() {
  if (!s || !video.duration) return;
  const at = Math.min(Math.max(0, s.pos), video.duration - 0.05);
  if (Math.abs(video.currentTime - at) > 0.12) video.currentTime = at;
}
video.addEventListener('loadedmetadata', () => {
  if (!url || !leader) return;
  setHead();
  loaded = true;
  if (!needsTap) play();
});
video.addEventListener('playing', () => {
  loaded = true;
  needsTap = false;
  hideAsk();
});
video.addEventListener('ended', () => {
  ended = true;
  sync();
});
video.addEventListener('error', () => {
  if (!url || !leader || !key) return;
  needsTap = true;
  ask(ui('未能播放这首歌，可用手机切歌'), ui('重新加载'));
});
// The external player owns its tracks and lyrics. It does not publish a
// playhead, so use elapsed time only for this recording. A remote pause
// releases the frame and resume seeks a new player to the last estimate.
let stream = null;
function openStream() {
  if (stream && key === s.current.key && seq === s.seq) return;
  unload();
  key = s.current.key;
  seq = s.seq;
  stage.classList.add('playing', 'streaming');
  showFull();
  const active = (stream = {
    requested: performance.now(),
    started: null,
    offset: Math.floor(s.pos),
    failed: false,
  });
  if (s.paused) {
    describe();
    flash(ui('已暂停'), true);
    return;
  }
  const vid = s.current.bvid;
  if (!/^BV1[A-Za-z0-9]{9}$/.test(vid)) {
    active.failed = true;
    return;
  }
  const frame = document.createElement('iframe');
  active.frame = frame;
  frame.title = s.current.title + ' · ' + s.current.artist;
  frame.allow = 'autoplay; fullscreen; picture-in-picture';
  frame.allowFullscreen = true;
  frame.referrerPolicy = 'no-referrer';
  frame.onload = () => {
    if (stream !== active || active.started !== null) return;
    active.started = performance.now() + 1800;
    flash('');
  };
  frame.onerror = () => {
    active.failed = true;
  };
  frame.src =
    'https://player.bilibili.com/player.html?bvid=' +
    vid +
    '&autoplay=1&danmaku=0&muted=0' +
    (active.offset ? '&t=' + active.offset : '');
  flash(ui('正在打开伴奏…'), true);
  stage.insertBefore(frame, $('info'));
}
function streamReport(req) {
  const now = performance.now();
  const pending = stream.started === null;
  req.key = key;
  req.seq = seq;
  req.health = s.paused ? 'paused' : pending || now < stream.started ? 'waiting' : 'playing';
  if (s.paused) return;
  if (stream.failed || (pending && now - stream.requested > 18000)) {
    req.streamFailed = true;
    return;
  }
  if (pending) return;
  const estimate = stream.offset + Math.max(0, now - stream.started) / 1000;
  req.pos = Math.min(estimate, s.current.duration);
  if (estimate >= s.current.duration + 3) req.ended = true;
}
function unload() {
  if (stream) {
    if (stream.frame) stream.frame.remove();
    stream = null;
    stage.classList.remove('streaming');
  }
  clearTimeout(lyricRetry);
  lyricRequest++;
  key = '';
  seq = 0;
  url = '';
  currentId = '';
  ended = false;
  loaded = false;
  needsTap = false;
  activeLine = -2;
  video.pause();
  video.removeAttribute('src');
  video.load();
  stage.classList.remove('playing');
  $('city-lights').hidden = true;
  $('karaoke').hidden = true;
  $('info').style.opacity = '0';
  $('successor').style.opacity = '0';
  flash('');
  hideAsk();
}
function describe() {
  if (!s || !s.current) return;
  $('title').textContent = s.current.title;
  $('artist').textContent =
    s.current.artist +
    '  ·  ' +
    (s.original ? (s.current.kind === '导唱' ? ui('导唱') : ui('原唱')) : ui('伴奏'));
  $('info').style.opacity = '1';
  clearTimeout(infoTimer);
  infoTimer = setTimeout(() => {
    $('info').style.opacity = '0';
  }, 4300);
}
function loadLyrics(id, attempt = 0) {
  clearTimeout(lyricRetry);
  const request = ++lyricRequest;
  lines = [];
  activeLine = -2;
  lyricMode = '';
  $('karaoke').hidden = true;
  if (!s.current.lyrics) return;
  api('lyrics/' + id, null, 12000)
    .then((data) => {
      if (currentId === id && request === lyricRequest) {
        lines = data.lines || [];
        lyricMode = data.status;
        activeLine = -2;
      }
    })
    .catch((error) => {
      if (!leader || !key || currentId !== id || request !== lyricRequest) return;
      if (error.code === 404 || error.code === 403) {
        flash(ui('暂时没有同步歌词'));
        return;
      }
      if (!attempt) flash(ui('正在重新连接歌词…'));
      // The media can continue playing when only the timed-text request was lost.
      lyricRetry = setTimeout(
        () => {
          if (leader && key && currentId === id && request === lyricRequest) loadLyrics(id, attempt + 1);
        },
        Math.min(12000, 700 * Math.pow(2, Math.min(5, attempt))),
      );
    });
}
function apply(data) {
  lastContact = Date.now();
  if (!data.master) {
    if (leader || key) unload();
    leader = false;
    joining = false;
    s = null;
    ask(ui('另一个屏幕正在播放'), ui('改在这里播放'));
    return;
  }
  leader = true;
  joining = false;
  const prev = s,
    reconnect = forcedPause;
  forcedPause = false;
  s = data;
  if (!s.current) {
    if (key || !$('prompt').hidden) unload();
    if (reconnect) flash(ui('已连接'));
    return;
  }
  if (s.current.source === 'online') {
    openStream();
    return;
  }
  if (stream) unload();
  const changed = key !== s.current.key,
    reload = changed || !url || s.original !== (prev && prev.original);
  const revision = s.seq !== seq;
  key = s.current.key;
  seq = s.seq;
  stage.classList.add('playing');
  showFull();
  if (changed || (prev && prev.timing !== s.timing)) {
    currentId = s.current.id;
    loadLyrics(currentId);
  }
  if (reload) {
    $('city-lights').hidden = !s.current.practice;
    ended = false;
    needsTap = false;
    loaded = false;
    stalled = 0;
    lastTime = -1;
    if (changed) retried = false;
    url = '/media/' + currentId + '/' + (s.original ? 'original' : 'instrumental');
    video.pause();
    video.src = url;
    video.load();
    hideAsk();
    describe();
  } else if (revision && loaded) {
    ended = false;
    setHead();
    stalled = 0;
  }
  if (reconnect) {
    flash(ui('已重新连接'));
    setHead();
  }
  if (prev && prev.offset !== s.offset && !changed)
    flash(ui('歌词 ') + (s.offset > 0 ? '+' : '') + fmt(s.offset) + ui(' 秒'));
  if (video.volume !== s.volume) {
    try {
      video.volume = s.volume;
    } catch (e) {}
  }
  if (s.paused) {
    if (!video.paused) video.pause();
    if (!prev || !prev.paused || revision) flash(ui('已暂停'), true);
  } else {
    if (prev && prev.paused) flash('');
    if (!needsTap && loaded && video.paused && !ended) play();
  }
  if (video.currentTime !== lastTime || s.paused || needsTap || ended || !loaded) {
    lastTime = video.currentTime;
    stalled = 0;
  } else if (!stalled) stalled = Date.now();
  else if (Date.now() - stalled > 9000) {
    if (!retried) {
      url = '';
      retried = true;
      flash(ui('正在重新加载…'));
    } else {
      needsTap = true;
      ask(ui('画面暂停，请重试或用手机切歌'), ui('重新加载'));
    }
  }
  $('successor').textContent = s.next ? ui('下一首  ·  ') + s.next.title : '';
}
function setPoll(ms) {
  if (ms === pollMs) return;
  clearInterval(pollTimer);
  pollMs = ms;
  pollTimer = setInterval(sync, ms);
}
async function sync() {
  if (busy || performance.now() < pausePollsUntil) return;
  busy = true;
  const req = { screen: screenID, claim: claim, join: joining || leader };
  claim = false;
  if (stream) streamReport(req);
  else if (key) {
    req.key = key;
    req.seq = seq;
    if (loaded && !video.seeking) req.pos = video.currentTime;
    if (ended) req.ended = true;
    req.health = video.error
      ? 'error'
      : needsTap
        ? 'blocked'
        : s.paused
          ? 'paused'
          : stalled && Date.now() - stalled > 3000
            ? 'stall'
            : !loaded || video.paused
              ? 'waiting'
              : 'playing';
  }
  let fast = false;
  try {
    const data = await api('screen', req, 2800);
    storageNotice(false);
    apply(data);
    fast = !!(leader && s && s.current);
  } catch (e) {
    if (e.reason === 'storage_offline') {
      forcedPause = true;
      if (key) unload();
      storageNotice(true);
      return;
    }
    if (Date.now() - lastContact > 3900) {
      forcedPause = true;
      if (stream) unload();
      video.pause();
      flash(ui('正在重新连接 Mac…'), true);
    }
  } finally {
    busy = false;
    setPoll(fast ? 180 : 375);
  }
}
$('accept').onclick = () => {
  if (!leader) {
    claim = true;
    hideAsk();
    sync();
    return;
  }
  if (video.error || stalled) {
    url = '';
    needsTap = false;
    hideAsk();
    sync();
    return;
  }
  needsTap = false;
  play();
};
async function control(action, value) {
  if (!s || !key) return;
  try {
    await api('command', { action, key, value });
    sync();
  } catch (e) {
    flash(e.message);
  }
}
document.addEventListener('keydown', (e) => {
  if (e.repeat || e.target.closest?.('[data-language]')) return;
  if (e.key === 'Enter' || e.key === ' ') {
    e.preventDefault();
    if (!$('prompt').hidden) $('accept').click();
    else if (!isFull()) toggleFull();
    else if (key) control('pause', !s.paused);
  } else if (e.key === 'f') toggleFull();
  else if (e.key === 'MediaTrackNext') control('skip');
  else if (e.key === 'MediaPlayPause' && s) control('pause', !s.paused);
});
video.onclick = () => {
  if (!isFull()) toggleFull();
  else describe();
};

// A single clipped duplicate preserves CJK/Latin layout and the pause between words.
let edges = [],
  oldAt = -1,
  width = 0;
function fit(el, factor) {
  el.style.fontSize = factor + 'vw';
  const ratio = el.scrollWidth / (window.innerWidth * 0.92);
  if (ratio > 1) el.style.fontSize = factor / ratio + 'vw';
}
function repaint(i) {
  activeLine = i;
  const item = lines[i];
  $('karaoke').hidden = false;
  $('line').textContent = $('lit').textContent = item.text;
  $('coming').textContent = lines[i + 1] ? lines[i + 1].text : '';
  fit($('lyric'), 4.1);
  fit($('coming'), 2.75);
  const node = $('line').firstChild;
  width = $('line').getBoundingClientRect().width;
  const range = document.createRange();
  edges = [0];
  let p = 0;
  if (node) {
    range.setStart(node, 0);
    for (const word of item.words) {
      p += word.text.length;
      range.setEnd(node, Math.min(p, node.length));
      edges.push(range.getBoundingClientRect().width);
    }
  }
}
function sweep(t) {
  if (!s || !s.lyrics || !lines.length || !key) {
    $('karaoke').hidden = true;
    return;
  }
  let i = -1;
  for (let n = 0; n < lines.length && lines[n].start <= t; n++) i = n;
  if (i < 0 || t > lines[i].end + 0.55) {
    if (i + 1 < lines.length && lines[i + 1].start - t <= 3.8) i++;
    else if (i < 0 || t > lines[i].end + 1.5) {
      $('karaoke').hidden = true;
      return;
    }
  }
  if (i !== activeLine || $('karaoke').hidden) repaint(i);
  const item = lines[i];
  const before = item.start - t;
  const cue = $('cue');
  cue.hidden = before <= 0 || before > 3.2 || (i > 0 && item.start - lines[i - 1].end < 4);
  if (!cue.hidden) {
    const count = Math.min(3, Math.ceil(before));
    if (cue.dataset.count !== String(count)) cue.dataset.count = String(count);
  }
  let px = 0;
  for (let j = 0; j < item.words.length; j++) {
    const w = item.words[j];
    if (w.start > t) break;
    const f = Math.min(1, Math.max(0, (t - w.start) / Math.max(0.01, w.end - w.start)));
    px = edges[j] + f * (edges[j + 1] - edges[j]);
  }
  $('lit').style.width = (t >= item.end ? width : px || 0) + 'px';
}
window.addEventListener('resize', () => {
  activeLine = -2;
});
function frame(ts) {
  if (!stream && s && key && ts - oldAt >= 30) {
    oldAt = ts;
    const t = video.currentTime;
    $('bar').firstElementChild.style.width = (100 * t) / (video.duration || 1) + '%';
    $('successor').style.opacity = s.next && video.duration - t < 12 ? '1' : '0';
    sweep(t - s.offset);
  }
  requestAnimationFrame(frame);
}
function pairOnHost() {
  const pair = document.querySelector('.pair');
  pair.querySelector('b').textContent = ui('回到点歌页，选一首歌');
  pair.querySelector('p').textContent = ui('在本机的另一个标签页打开');
}
async function intro() {
  try {
    const address = (await api('library')).base;
    const pair = document.querySelector('.pair');
    const local = localDisplay(address);
    if (local) {
      pair.querySelector('img').hidden = true;
      pairOnHost();
      document.querySelector('.kicker').innerHTML = '<i></i> LOCAL PLAYER';
    } else {
      pair.querySelector('img').src = '/qr.png';
    }
    $('address').textContent = address;
    pair.hidden = false;
  } catch (e) {
    setTimeout(intro, 3000);
  }
}
initLanguage(() => {
  if (document.querySelector('.pair img').hidden) pairOnHost();
  showFull();
  if (!$('fullscreen').hidden) $('fullscreen').focus();
});
intro();
sync();
setPoll(375);
requestAnimationFrame(frame);
