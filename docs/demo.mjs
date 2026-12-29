import { cueAt, lines } from './song.mjs';

const byId = (id) => document.getElementById(id);
const audio = document.querySelector('audio');
const seek = byId('seek');
const text = {
  en: {
    name: 'Echo',
    title: 'City Lights',
    sub: '灯火亮起来',
    artist: 'Echo KTV · Original',
    heading: 'Try a song with Echo KTV',
    intro: 'Press play, then pick a line on the remote. Both screens run in this tab.',
    jump: 'Jump to a line',
    tour: 'Explore the app ↓',
    gallery: 'Inside the app',
    about:
      'Explore the phone controls from a real session with a sample library. Tap any screenshot to enlarge it.',
    note: 'City Lights is an original practice track. No account or microphone needed.',
    setup: 'Set up your own room ↗',
    language: '简体中文',
    play: 'Play',
    pause: 'Pause',
    restart: 'Restart',
    mute: 'Mute',
    unmute: 'Unmute',
    seek: 'Playback position',
    close: 'Close',
    expand: 'Expand display',
    collapse: 'Exit large display',
    error: 'Audio unavailable. Check your connection and try again.',
    shots: ['Choose a song', 'Browse the library', 'Manage the queue', 'Control playback', 'Sync lyrics'],
  },
  zh: {
    name: '回声',
    title: '灯火亮起来',
    sub: 'City Lights',
    artist: '回声 KTV · 原创',
    heading: '来唱一首《灯火亮起来》',
    intro: '按播放键开唱，点任意一句歌词就能跳唱。手机和电视都在这一页里。',
    jump: '点一句，跳到那里',
    tour: '看看真实界面 ↓',
    gallery: '手机上的回声 KTV',
    about: '这些截图来自装有示例曲库的本地版。点开任意一张，看看实际操作界面。',
    note: '《灯火亮起来》是原创练习曲。试唱无需账号，也不会打开麦克风。',
    setup: '在家搭建自己的 KTV ↗',
    language: 'English',
    play: '播放',
    pause: '暂停',
    restart: '从头播放',
    mute: '静音',
    unmute: '取消静音',
    seek: '播放进度',
    close: '关闭',
    expand: '放大电视画面',
    collapse: '退出大屏',
    error: '伴奏加载失败，请检查网络后重试。',
    shots: ['选一首歌', '浏览曲库', '调整队列', '控制播放', '校准歌词'],
  },
};
const requested = new URL(location.href).searchParams.get('lang');
let lang =
  requested === 'zh' || requested === 'en' ? requested : navigator.language.startsWith('zh') ? 'zh' : 'en';
const time = (t) => '0:' + String(Math.floor(t)).padStart(2, '0');
const label = (id, name) => {
  const el = byId(id);
  el.title = text[lang][name];
  el.setAttribute('aria-label', el.title);
};

const rows = lines.map((lyric, i) => {
  const button = document.createElement('button');
  const stamp = document.createElement('span');
  const start = 4 * (i + 1);
  stamp.textContent = time(start);
  button.append(stamp, lyric);
  button.onclick = () => jump(start);
  byId('lines').append(button);
  return button;
});

let frame, active;
function render() {
  const t = Math.min(36, audio.currentTime);
  const cue = cueAt(t);
  if (active !== cue.index) {
    active = cue.index;
    byId('line').textContent = cue.current;
    byId('nextLine').textContent = cue.next;
    rows.forEach((button, i) => button.setAttribute('aria-current', String(i === active)));
  }
  byId('line').style.setProperty('--fill', cue.fraction * 100 + '%');
  byId('meter').style.width = (t / 36) * 100 + '%';
  seek.value = t;
  seek.style.setProperty('--done', (t / 36) * 100 + '%');
  byId('clock').textContent = time(t);
}
function tick() {
  render();
  if (!audio.paused) frame = requestAnimationFrame(tick);
}
function reflect() {
  const playing = !audio.paused;
  document.body.classList.toggle('playing', playing);
  document.body.classList.toggle('muted', audio.muted);
  label('play', playing ? 'pause' : 'play');
  label('tvPlay', playing ? 'pause' : 'play');
  label('mute', audio.muted ? 'unmute' : 'mute');
  label('expand', document.body.classList.contains('large') ? 'collapse' : 'expand');
  cancelAnimationFrame(frame);
  tick();
}
function showError() {
  byId('error').hidden = false;
  byId('error').textContent = text[lang].error;
}
// Small, self-contained audio. Seeking works even on a static host with no byte ranges.
async function loadTrack() {
  const controls = [byId('play'), byId('tvPlay'), byId('restart'), seek, ...rows];
  controls.forEach((control) => (control.disabled = true));
  try {
    const response = await fetch('assets/city-lights.mp3');
    if (!response.ok) throw new Error('Track unavailable');
    const blob = await response.blob();
    audio.src = URL.createObjectURL(blob);
  } catch {
    showError();
  } finally {
    controls.forEach((control) => (control.disabled = false));
  }
}
async function toggle() {
  if (!audio.paused) return audio.pause();
  byId('error').hidden = true;
  if (!audio.src || audio.error) await loadTrack();
  try {
    await audio.play();
  } catch (e) {
    if (e.name !== 'AbortError') showError();
  }
}
function jump(t) {
  audio.currentTime = t;
  render();
}
audio.onplay = audio.onpause = audio.onended = audio.onvolumechange = reflect;
audio.onseeked = audio.onloadedmetadata = render;
audio.onerror = showError;
byId('play').onclick = byId('tvPlay').onclick = toggle;
byId('restart').onclick = () => jump(0);
byId('mute').onclick = () => {
  audio.muted = !audio.muted;
};
seek.oninput = () => jump(Number(seek.value));

function expand() {
  const large = document.body.classList.toggle('large');
  document.querySelector('.remote').inert = large;
  document.querySelector('header').inert = large;
  document.querySelector('.intro').inert = large;
  byId('photos').inert = large;
  document.querySelector('footer').inert = large;
  byId('expand').focus({ preventScroll: true });
  reflect();
}
byId('expand').onclick = expand;
const dialog = document.querySelector('dialog');
byId('close').onclick = () => dialog.close();
dialog.onclick = (event) => {
  if (event.target === dialog) dialog.close();
};
document.addEventListener('keydown', (event) => {
  if (dialog.open || event.repeat) return;
  if (event.key === 'Escape' && document.body.classList.contains('large')) expand();
  if (event.code === 'Space' && event.target === document.body) {
    event.preventDefault();
    toggle();
  }
});

function translate() {
  const words = text[lang];
  document.documentElement.lang = lang === 'zh' ? 'zh-CN' : 'en';
  document.title = words.title + ' · Echo KTV';
  document.querySelectorAll('[data-copy]').forEach((el) => {
    el.textContent = words[el.dataset.copy];
  });
  byId('language').textContent = words.language;
  byId('install').href =
    'https://github.com/aaronguostudio/echo-ktv-local' +
    (lang === 'zh' ? '/blob/main/README.zh-CN.md' : '#start-on-macos');
  for (const id of ['close', 'seek', 'restart']) label(id, id);
  byId('gallery').replaceChildren();
  ['home', 'library', 'queue', 'control', 'timing'].forEach((key, i) => {
    const button = document.createElement('button');
    const img = new Image(390, 844);
    img.alt = '';
    img.loading = 'lazy';
    img.src = 'screens/' + lang + '-' + key + '.png';
    button.append(img, words.shots[i]);
    button.onclick = () => {
      const full = dialog.querySelector('img');
      full.src = img.src;
      full.alt = words.shots[i];
      byId('caption').textContent = words.shots[i];
      dialog.showModal();
    };
    byId('gallery').append(button);
  });
  if (!byId('error').hidden) showError();
  reflect();
}
byId('language').onclick = () => {
  lang = lang === 'zh' ? 'en' : 'zh';
  const url = new URL(location.href);
  url.searchParams.set('lang', lang);
  history.replaceState(null, '', url);
  translate();
};
translate();
loadTrack();
