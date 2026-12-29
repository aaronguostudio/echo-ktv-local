'use strict';
let library = [],
  practice = null,
  instantPicks = [],
  base = location.origin,
  stats = {},
  state = null,
  haveVersion = -1,
  libraryLoading = false,
  offline = false;
let page = 'home',
  param = '',
  searchRows = [],
  readyMatches = null,
  incomingMatches = [],
  searching = false,
  searchError = false,
  searchToken = 0,
  debounce;
let toastTimer,
  focused,
  pickerSeq = 0,
  chosen = [],
  originTrack,
  candidates = [],
  generation = 0,
  detailTrack = null,
  songInfo = {};
let dragging = false,
  recentState = '';
const byId = new Map(),
  starts = new Map();
const navigation = [
  ['home', 'disc-3', '点歌'],
  ['library', 'library-big', '曲库'],
  ['queue', 'list-music', '已点'],
  ['likes', 'heart', '收藏'],
  ['control', 'sliders-horizontal', '控制'],
];
const picks = [
  '周杰伦',
  '陈奕迅',
  '张学友',
  '林俊杰',
  '王菲',
  '邓丽君',
  '张惠妹',
  '刘德华',
  '薛之谦',
  '孙燕姿',
  '姜育恒',
  'Taylor Swift',
];
const albums = [
  {
    title: '周杰伦精选',
    badge: '歌手特辑',
    aside: 'JAY CHOU',
    design: 'tangerine',
    filter: (t) => t.artist === '周杰伦',
  },
  {
    title: '港乐时光机',
    badge: '粤语经典',
    aside: 'HONG KONG',
    design: 'violet',
    filter: (t) => t.lang === '粤语',
    extra: [
      ['陈奕迅', '富士山下'],
      ['张学友', '遥远的她'],
      ['陈奕迅', 'K歌之王'],
      ['陈百强', '偏偏喜欢你'],
      ['王菲', '暧昧'],
      ['张国荣', '追'],
      ['陈慧娴', '千千阙歌'],
    ],
  },
  {
    title: '华语慢情歌',
    badge: '一起合唱',
    aside: 'LOVE SONGS',
    design: 'leaf',
    filter: (t) =>
      [
        '十年',
        '七里香',
        '爱在西元前',
        '姊妹',
        '甜蜜蜜',
        '一路上有你',
        '不要对他说',
        '背对背拥抱',
        '解脱',
        '听海',
        '小酒窝',
        '你最珍贵',
        '再回首',
      ].includes(t.title),
  },
];
albums.push({
  title: '英文经典',
  badge: '英文点唱',
  aside: 'SING ALONG',
  design: 'sky',
  filter: english,
});
const moods = [
  '爱在西元前',
  '十年',
  '七里香',
  '晴天',
  '甜蜜蜜',
  '青花瓷',
  '再回首',
  '稻香',
  '听海',
  '小酒窝',
  '明年今日',
  '告白气球',
];
const subnav = ['全部', '可切人声', '纯伴奏', '可调歌词'];
const labelVoice = (t) => (t.kind === '导唱' ? ui('导唱') : ui('原唱'));
const getSong = (id) => byId.get(id);
function songTitle(t) {
  const i = t.title.lastIndexOf('+');
  if (i <= 0 || !t.artist) return t.title;
  const credit = t.title
    .slice(i + 1)
    .trim()
    .toLowerCase();
  return credit && t.artist.split('/').some((person) => person.trim().toLowerCase() === credit)
    ? t.title.slice(0, i).trim()
    : t.title;
}
const subtxt = (t) => [t.artist || ui('未知歌手'), ui(t.lang)].filter(Boolean).join(' · ');
const trim = (x) =>
  String(x)
    .toLowerCase()
    .replace(/[\s·+（）()，。?？!！,《》_-]/g, '');
const active = () => document.activeElement;
const renderArt = (t) =>
  t.practice
    ? '<img alt="" src="/static/city-lights.svg">'
    : t.embedded || t.source === 'open' || t.artist === 'RocketKaraoke'
      ? '<span class="vinyl hue' + (t.id.charCodeAt(1) % 5) + '"><img alt="" src="/static/record.svg"></span>'
      : '<img alt="" src="/art/' + t.id + '.jpg?v=2" loading="lazy">';
const isQueued = (id) => state.current?.id === id || state.queue.some((t) => t.id === id);
const btn = (action, label, symbol, extra = '', attr = '') =>
  '<button class="ib ' +
  extra +
  '" aria-label="' +
  html(label) +
  '" title="' +
  html(label) +
  '" data-do="' +
  action +
  '" ' +
  attr +
  '>' +
  icon(symbol) +
  '</button>';
const ids = (k) => ' data-id="' + html(k) + '"';
const navlink = (to, text, svg = '', cl = '') =>
  '<a class="' + cl + '" href="#' + to + '">' + (svg ? icon(svg) : '') + html(text) + '</a>';
const head = (title, more = '', href = '') =>
  '<div class="section-head"><h2>' +
  html(title) +
  '</h2>' +
  (href
    ? '<a href="#' + href + '">' + html(more) + icon('chevron-right') + '</a>'
    : more
      ? '<span>' + html(more) + '</span>'
      : '') +
  '</div>';
function message(text) {
  $('toast').textContent = text;
  $('toast').hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => ($('toast').hidden = true), 2300);
}
function showSheet(label, body) {
  $('toast').hidden = true;
  if ($('overlay').hidden) focused = active();
  $('sheet').setAttribute('aria-label', label);
  $('sheet').innerHTML =
    '<div class="sheet-head"><h2>' + html(label) + '</h2>' + btn('close', ui('关闭'), 'x') + '</div>' + body;
  $('overlay').hidden = false;
  document.body.classList.add('modal');
  $('sheet').scrollTop = 0;
  $('sheet').focus({ preventScroll: true });
}
function closeSheet() {
  ++pickerSeq;
  $('overlay').hidden = true;
  $('sheet').textContent = '';
  document.body.classList.remove('modal');
  if (focused && document.contains(focused)) focused.focus({ preventScroll: true });
  focused = null;
}
function empty(sym, title, desc, link = 'home', label = ui('去点歌')) {
  return (
    '<div class="blank">' +
    icon(sym) +
    '<b>' +
    html(title) +
    '</b><p>' +
    html(desc) +
    '</p>' +
    (link ? navlink(link, label, '', 'pill light') : '') +
    '</div>'
  );
}
function shelf(n) {
  if (n === 0 && (sourceStatus.core || !library.some(albums[0].filter))) {
    return {
      title: ui('我的曲库'),
      badge: ui('本地精选'),
      aside: 'MY MUSIC',
      design: 'tangerine',
      id: '',
      filter: () => true,
    };
  }
  const album = albums[n];
  return { ...album, title: ui(album.title), badge: ui(album.badge) };
}
function songsFor(n) {
  return library.filter(shelf(n).filter);
}
function shelfIds() {
  return albums
    .map((a, i) => i)
    .filter((i) => {
      if (sourceStatus.core && (i === 1 || i === 2)) return false;
      return songsFor(i).length > 0 || (i === 3 && openSongs.length > 0);
    });
}
function alternateMatch(local, query) {
  if (Array.isArray(query.ready)) return query.ready.includes(local.id);
  if (query.lang && query.lang !== local.lang) return false;
  const stem = (t) =>
    trim(t.replace(/[（(](?:MV\s*版|KTV\s*版|现场画面|和声版?|伴奏|导唱|拼音版)[）)]$/i, ''));
  const artists = (t) =>
    t
      .split(/[·、/＆&+]/)
      .map(trim)
      .filter(Boolean);
  const members = artists(local.artist);
  return (
    stem(local.title) === stem(query.title) &&
    (!query.artist || artists(query.artist).every((m) => members.includes(m)))
  );
}
// A request belongs to a song, not to any particular transfer or provider.
const pendingPicks = new Set();
const identity = (t) => JSON.stringify([t.artist, t.title, t.lang || '']);
const requestFor = (t) =>
  state.jobs.find(
    (j) =>
      (t.id && j.id === t.id) ||
      ((!t.id || flagged(t.id)) && j.source === 'auto' && identity(t) === identity(j)),
  );
const recentSongs = () =>
  library
    .filter((t) => t.added)
    .sort((a, b) => b.added - a.added)
    .slice(0, 20);

function needsOnline(t) {
  if (t.instant) return false;
  if (requestFor(t)?.resumeLocal) return false;
  const matches = (song) => trim(song.artist + song.title) === trim(t.artist + t.title);
  return !t.ready?.length && !incomingMatches.some(matches) && !openSongs.some(matches);
}
function waitNote() {
  if (!state.onlineWait) return '';
  return (
    '<div class="wait-note">' +
    icon('clock') +
    `<span>${ui('新歌获取暂停，稍后再试')}</span><a href="#library">${ui('唱本地歌曲')}</a></div>`
  );
}

function songRow(t, mode = 'song', pos = 0) {
  const i = chosen.push(t) - 1,
    local = !!t.id,
    same = (song) =>
      song && (local ? song.id === t.id : t.ready?.includes(song.id) || identity(t) === identity(song)),
    queued = same(state.current) || state.queue.some(same),
    fav = local && state.favorites.includes(t.id);
  const now = same(state.current);
  const job = requestFor(t);
  const waiting = (job && !job.failed) || pendingPicks.has(identity(t));
  const click = t.source === 'online' ? 'stream-info' : mode === 'song' ? 'sing' : 'info';
  const minutes = !local && !waiting && needsOnline(t) && (job?.retryMinutes || state.onlineWait);
  const disabled = minutes ? ' disabled' : '';
  const label = minutes
    ? minutes + ui(' 分钟后')
    : now && state.online && !state.paused
      ? ui('正在唱')
      : queued
        ? ui('已点', 'Queued')
        : waiting
          ? ui('准备中')
          : job?.failed && !t.instant
            ? ui('重试')
            : ui('点歌');
  const artwork = local ? renderArt(t) : icon('music-2');
  let tools = '';
  if (mode === 'queue') {
    if (pos) tools += btn('top', ui('置顶 ') + t.title, 'arrow-up-to-line', 'mobile-also', ids(t.key));
    tools += btn('remove', ui('移除 ') + t.title, 'x', 'mobile-also', ids(t.key));
  } else if (mode !== 'mini') {
    if (local)
      tools += btn(
        'favorite',
        (fav ? ui('取消收藏 ') : ui('收藏 ')) + t.title,
        'heart',
        'heart ' + (fav ? 'loved' : ''),
        ids(t.id),
      );
    const status = queued || waiting;
    const symbol = minutes
      ? 'clock'
      : waiting
        ? 'loader-circle'
        : now && state.online && !state.paused
          ? 'audio-lines'
          : queued
            ? 'check'
            : 'plus';
    tools +=
      '<button data-do="' +
      (local && !status && !flagged(t.id) ? 'add' : 'pick') +
      '" data-idx="' +
      i +
      '" class="pick sing-button' +
      (status ? ' selected' : '') +
      (waiting ? ' busy' : '') +
      (minutes ? ' cooling' : job?.failed && !t.instant ? ' retry' : '') +
      '"' +
      disabled +
      ' aria-label="' +
      html(label + ' ' + songTitle(t) + (local ? '' : ' ' + subtxt(t))) +
      '"' +
      (local ? ids(t.id) : '') +
      '>' +
      icon(symbol) +
      '<span>' +
      label +
      '</span></button>';
  }
  const meta = local
    ? (t.kind === '伴奏' ? `<em>${ui('伴奏版')}</em>` : '') +
      (t.kind === '音频' ? `<em>${ui('音频')}</em>` : t.kind === '导唱' ? `<em>${ui('导唱版')}</em>` : '')
    : '';
  return (
    '<div class="song' +
    (now ? ' live' : '') +
    '">' +
    (mode === 'queue' ? '<span class="num">' + String(pos + 1).padStart(2, '0') + '</span>' : '') +
    '<button data-do="' +
    click +
    '"' +
    disabled +
    ' data-idx="' +
    i +
    '" class="rowtap"><span class="thumb">' +
    artwork +
    '</span><span class="songtext"><strong>' +
    html(songTitle(t)) +
    '</strong><small>' +
    (flagged(t.id) ? `<em class="warn">${ui('待核对')}</em>` : '') +
    meta +
    html(subtxt(t)) +
    '</small></span></button>' +
    (mode === 'song' && local ? '<time>' + clock(t.duration) + '</time>' : '') +
    tools +
    '</div>'
  );
}
function rows(items, mode = 'song') {
  return '<div class="songs">' + items.map((s, i) => songRow(s, mode, i)).join('') + '</div>';
}
function hero(i, large = false) {
  const a = shelf(i),
    list = songsFor(i),
    pic = list.find((t) => t.id) || (i === 3 ? openSongs[0] : null);
  return (
    '<a class="hero ' +
    a.design +
    (large ? ' detail' : '') +
    '" href="#mix/' +
    i +
    '"><div class="type"><div class="over">' +
    icon('audio-lines') +
    a.badge +
    '</div><strong>' +
    a.title +
    '</strong>' +
    (large
      ? '<div class="hero-count">' +
        (list.length ? list.length + ui(' 首本地歌曲') : openSongs.length + ui(' 首可下载')) +
        '</div>'
      : '<span class="sp">' +
        (list.length ? list.length + ui(' 首歌 ') : openSongs.length + ui(' 首可下载 ')) +
        icon('arrow-right') +
        '</span>') +
    '</div><div class="sleeve"><img class="disc" src="/static/record.svg" alt=""><div class="album-cover">' +
    (pic ? renderArt(pic) : '') +
    '<span>' +
    a.aside +
    '</span></div></div></a>'
  );
}
function collections() {
  return (
    '<div class="hero-clip"><div class="hero-list" id="mixes">' +
    shelfIds()
      .map((i) => hero(i))
      .join('') +
    '</div></div>'
  );
}
function artistButtons(all = false) {
  const available = [...new Set(library.map((t) => t.artist))];
  const names = [...new Set([...picks.filter((x) => available.includes(x)), ...available])];
  const items = names.slice(0, all ? 20 : 8);
  return (
    '<div class="singers">' +
    items
      .map(
        (name, i) =>
          '<a href="#find/' +
          encodeURIComponent(name) +
          '" class="artist a' +
          (i % 4) +
          '">' +
          html(name) +
          '</a>',
      )
      .join('') +
    '</div>'
  );
}
function practiceCard() {
  const job = state.jobs.find((j) => j.id === practice.id);
  const waiting = job && !job.failed;
  const action = waiting ? ui('正在准备') : job ? ui('重新试唱') : ui('试唱 36 秒');
  return `<article class="practice">
    <div class="practice-art" aria-hidden="true"><img src="/static/record.svg" alt=""></div>
    <div class="practice-copy">
      <small>${ui('离线试唱 · 中英双语')}</small>
      <h2>${html(practice.title)}</h2>
      <button class="pill" data-do="practice" ${waiting ? 'disabled' : ''}>
        ${icon(waiting ? 'loader-circle' : 'play', !waiting)}${action}
      </button>
    </div>
  </article>
  <button class="bring-song" data-do="storage" aria-labelledby="import-action" aria-describedby="import-help">${icon('folder-open')}
    <span><span id="import-action">${ui('导入自己的伴奏')}</span><small id="import-help">${ui('音频或视频，可配同名歌词文件')}</small></span>${icon('chevron-right')}
  </button>`;
}
function homeView() {
  const picks = instantPicks.length ? head(ui('即点即唱')) + rows(instantPicks) : '';
  if (!library.length && (practice || openSongs.length)) {
    const local = practice
      ? practiceCard()
      : `<div class="section-head"><h2>${ui('第一首，想唱什么？')}</h2></div><button class="pill primary full-care" data-do="storage">` +
        icon('folder-open') +
        `${ui('导入本地歌曲')}</button>`;
    const starters = openSongs.length
      ? head(ui('英文伴奏'), ui('需联网')) +
        '<details class="song-credit"><summary>RocketKaraoke · CC BY 4.0</summary>' +
        credits() +
        '</details>' +
        openRows(openSongs)
      : '';
    return picks + local + starters;
  }
  const recent = recentSongs();
  const featured = Array.from(
    new Set([
      ...['国语', '粤语', '英语'].map((lang) => recent.find((t) => t.lang === lang)).filter(Boolean),
      ...recent,
    ]),
  ).slice(0, 3);
  const hits = moods.map((name) => library.find((i) => i.title === name)).filter(Boolean);
  if (!hits.length) hits.push(...library.slice(0, 10));
  return (
    picks +
    collections() +
    (recent.length
      ? head(ui('最近加入'), ui('查看 ') + recent.length + ui(' 首'), 'recent') + rows(featured)
      : '') +
    head(ui('随时开唱'), ui('本地 ') + library.length + ui(' 首'), 'library') +
    (hits.length
      ? rows(hits)
      : empty('hard-drive', ui('还没有本地歌曲'), ui('搜歌名或歌手，点一下就能准备。'), '')) +
    head(ui('按歌手点歌')) +
    artistButtons(true)
  );
}
function localView() {
  const vocals = library.some((t) => t.kind !== '伴奏');
  const n = Number(param) === 1 && !vocals ? 0 : Number(param) || 0;
  const list = [...library]
    .sort((a, b) => (b.added || 0) - (a.added || 0))
    .filter((t) => !n || (n === 3 ? t.lyrics : n === 1 ? t.kind !== '伴奏' : t.kind === '伴奏'));
  return (
    `<div class="section-head"><h2>${ui('本地曲库')}</h2><button class="opt" data-do="storage">` +
    icon('folder-open') +
    `${ui(' 导入歌曲')}</button></div>` +
    libraryActions() +
    '<div class="selectors local-tabs">' +
    subnav
      .map((label, i) =>
        i === 1 && !vocals
          ? ''
          : navlink('library/' + i, ui(label), '', 'chip' + (n === i ? ' selected' : '')),
      )
      .join('') +
    '</div>' +
    (n === 3
      ? '<p class="source-credit">' +
        list.length +
        `${ui(' 个版本有独立时间轴，可在「控制」里按唱声对齐。')}</p>`
      : '') +
    (list.length ? rows(list) : empty('music', ui('还没有这个版本'), ui('使用上面的搜索框找歌。'), '')) +
    head(ui('按歌手点歌')) +
    artistButtons(true)
  );
}
function linkBack() {
  return '<button data-do="back" class="back">' + icon('chevron-left') + `${ui('返回')}</button>`;
}
function queueView() {
  const now = state.current,
    wait = state.queue.length;
  return (
    head(
      ui('已点歌曲'),
      wait +
        (now ? 1 : 0) +
        ui(' 首') +
        (state.jobs.length ? ' · ' + state.jobs.length + ui(' 首待处理') : ''),
    ) +
    (now
      ? '<div class="nowcard">' +
        renderArt(now) +
        '<div><span>' +
        icon('audio-lines') +
        (state.paused ? ui('已暂停') : state.online ? ui('正在唱') : ui('待播放')) +
        '</span><b>' +
        html(songTitle(now)) +
        '</b><small>' +
        html(now.artist) +
        '</small></div>' +
        btn('pause', state.paused ? ui('继续播放') : ui('暂停'), state.paused ? 'play' : 'pause', 'key') +
        btn('skip', ui('切歌'), 'skip-forward', 'key') +
        '</div>'
      : '') +
    (state.jobs.length ? head(ui('准备歌曲')) + waitNote() + jobsHTML() : '') +
    (wait
      ? head(ui('接下来')) + rows(state.queue, 'queue')
      : !state.jobs.length
        ? empty(
            'list-music',
            now ? ui('接下来想唱什么？') : ui('还没有点歌'),
            ui('你和家人点的歌会按顺序排在这里。'),
          )
        : '')
  );
}
function jobsHTML() {
  return state.jobs
    .map((j) => {
      if (j.source === 'auto') {
        return (
          '<div class="job auto-job"><span class="thumb">' +
          icon(
            j.instant ? 'music-2' : j.retryMinutes ? 'clock' : j.failed ? 'circle-alert' : 'loader-circle',
          ) +
          '</span><div class="songtext"><strong>' +
          html(songTitle(j)) +
          '</strong><small>' +
          html(subtxt(j)) +
          '</small>' +
          (j.retryMinutes
            ? `<small class="wait-time">${ui('约 ')}` + j.retryMinutes + `${ui(' 分钟后可重试')}</small>`
            : '') +
          '</div>' +
          (j.failed
            ? (j.retryMinutes
                ? ''
                : j.instant
                  ? '<button class="opt" data-do="retry"' + ids(j.id) + `>${ui('点歌')}</button>`
                  : `<span class="unavailable">${ui('暂不可用')}</span><button class="opt" data-do="retry"` +
                    ids(j.id) +
                    `>${ui('重试')}</button>`) + btn('discard', ui('移除任务'), 'x', '', ids(j.id))
            : `<span class="pending-label">${ui('准备中')}</span>`) +
          '</div>'
        );
      }
      const fallback =
        j.failed && !j.source && library.find((t) => t.id !== j.id && !flagged(t.id) && alternateMatch(t, j));
      const row =
        '<div class="job"><span class="thumb">' +
        icon(j.failed ? 'circle-alert' : 'loader-circle') +
        '</span><div class="songtext"><strong>' +
        html(songTitle(j)) +
        '</strong><small>' +
        html(j.artist) +
        ' · ' +
        html(
          j.failed &&
            ['login_required', 'rate_limited', 'verification', 'held', 'restricted'].includes(j.code)
            ? ui('这版暂不可用')
            : j.failed
              ? ui(j.stage)
              : ui('准备中'),
        ) +
        '</small></div>' +
        (j.failed
          ? (j.retryable !== false
              ? '<button class="opt" data-do="retry"' + ids(j.id) + `>${ui('重试')}</button>`
              : '') +
            (j.code === 'reported'
              ? `<button class="opt" data-do="journal">${ui('核对')}</button>`
              : j.source
                ? `<button class="opt" data-do="storage">${ui('导入')}</button>`
                : '<button class="opt" data-do="switch"' + ids(j.id) + `>${ui('找另一版')}</button>`) +
            btn('discard', ui('移除任务'), 'x', '', ids(j.id))
          : '') +
        '</div>';
      return (
        row +
        (j.failed && !j.source && !fallback
          ? '<div class="job-follow">' +
            rememberButton(j, true) +
            `<button class="opt" data-do="storage">${ui('导入已有版本')}</button>` +
            '</div>'
          : '') +
        (fallback
          ? '<button class="fallback-action" data-do="use-local" data-id="' +
            fallback.id +
            '" data-job="' +
            j.id +
            '">' +
            icon('disc-3') +
            ui('改唱本地《') +
            html(fallback.title) +
            ui('》') +
            (fallback.kind === '伴奏' ? ui('伴奏版') : '') +
            icon('arrow-right') +
            '</button>'
          : '')
      );
    })
    .join('');
}
function searchView() {
  const q = $('query').value.trim();
  if (!q)
    return head(ui('热门歌手')) + artistButtons(true) + head(ui('大家都在唱')) + rows(library.slice(0, 7));
  const englishOnly = ['英文', '英文歌', '英语', '英语歌', 'english', 'englishsongs'].includes(trim(q));
  const free = openSongs.filter((t) => englishOnly || trim(t.title + t.artist).includes(trim(q)));
  const keys = new Set(searchRows.map((t) => trim(t.artist + t.title)));
  const local = readyMatches
    ? readyMatches.map(getSong).filter(Boolean)
    : library.filter((t) => {
        const a = trim(t.artist + t.title);
        return (
          (englishOnly && english(t)) ||
          a.includes(trim(q)) ||
          trim(t.title + t.artist).includes(trim(q)) ||
          keys.has(a)
        );
      });
  const visible = new Set(local.filter((t) => !flagged(t.id)).map((t) => t.id));
  const choices = searchRows.filter((t) => t.artist && !t.ready?.some((id) => visible.has(id)));
  const noMatch = !choices.length && !local.length && !free.length && !incomingMatches.length;
  return (
    (local.length ? head(ui('本地可唱'), local.length + ui(' 首')) + rows(local) : '') +
    (incomingMatches.length || free.length
      ? head(ui('可点唱')) + incomingRows(incomingMatches) + openRows(free)
      : '') +
    (searching
      ? `<p class="pending">${ui('正在搜索曲库…')}</p>`
      : choices.length
        ? head(local.length ? ui('更多歌曲') : ui('搜索结果')) + waitNote() + rows(choices)
        : noMatch
          ? empty(
              'search',
              searchError ? ui('暂时无法连接曲库') : ui('没找到这首歌'),
              ui('试试更短的歌名、歌手名或拼音首字母。'),
              '',
            )
          : '')
  );
}
function playerLink() {
  return (
    '<button class="connectline" data-do="join">' +
    icon('tv') +
    (localDisplay(base) ? `<span>${ui('打开本机播放页')}</span>` : `<span>${ui('连接客厅电视')}</span>`) +
    icon('chevron-right') +
    '</button>'
  );
}
function statusText() {
  if (offline) return ui('正在重连');
  if (localDisplay(base) && !state.online) return ui('本机播放');
  if (!state.online) return ui('连接电视');
  return (
    { blocked: ui('播放待确认'), error: ui('播放异常'), stall: ui('正在缓冲') }[state.health] ||
    (localDisplay(base) ? ui('本机已连接') : ui('客厅已连接'))
  );
}
function transport(t, mini = false) {
  const playing = !state.paused;
  return (
    '<div class="transport">' +
    (mini ? '' : btn('restart', ui('重唱'), 'rotate-ccw', 'restart key')) +
    btn('pause', playing ? ui('暂停') : ui('继续播放'), playing ? 'pause' : 'play', 'play key') +
    `<button class="ib skip key" aria-label="${ui('切歌')}" data-do="skip">` +
    icon('skip-forward') +
    (mini ? `<span>${ui('切歌')}</span>` : '') +
    '</button></div>'
  );
}
function slider(name, label, min, max, step, value) {
  return (
    '<input data-role="' +
    name +
    '" aria-label="' +
    html(label) +
    '" type="range" min="' +
    min +
    '" max="' +
    max +
    '" step="' +
    step +
    '" value="' +
    value +
    '" style="--level:' +
    ((value - min) / (max - min)) * 100 +
    '%">'
  );
}
function progress(t) {
  return (
    '<div class="scrub">' +
    slider('seek', ui('播放进度'), 0, t.duration, 0.1, state.pos) +
    '<div><span class="at">' +
    clock(state.pos) +
    '</span><span>' +
    clock(t.duration) +
    '</span></div></div>'
  );
}
function pairBlock() {
  if (localDisplay(base))
    return (
      '<div class="joinbox local-player">' +
      icon('monitor-play') +
      `<h3>${ui('在本机唱歌')}</h3><p>${ui('这里点歌，另一个标签页')}<br>${ui('播放伴奏和跟唱歌词。')}</p>` +
      `<a class="pill light" href="/tv" target="_blank" rel="noopener">${ui('打开播放页')}</a></div>`
    );
  return (
    `<div class="joinbox"><div class="qrshell"><img alt="${ui('手机点歌二维码')}" src="/qr.png"></div><h3>${ui('手机扫码点歌')}</h3><p>${ui('连接家里的 Wi-Fi 后')}<br>${ui('用手机相机扫码加入')}</p><button data-do="join" class="pill dark">` +
    icon('tv') +
    `${ui('电视播放')}</button></div>`
  );
}
function quickControls(t) {
  return (
    '<div class="quick"><button data-do="original" ' +
    (t.kind === '伴奏' ? 'disabled' : '') +
    '>' +
    icon(state.original ? 'mic-vocal' : 'audio-lines') +
    (t.kind === '伴奏' ? ui('纯伴奏') : state.original ? ui('切到伴奏') : ui('切到') + labelVoice(t)) +
    '</button><button data-do="lyrics" ' +
    (!t.lyrics ? 'disabled' : '') +
    '>' +
    icon(state.lyrics ? 'captions' : 'captions-off') +
    (t.embedded
      ? ui('内嵌歌词')
      : !t.lyrics
        ? ui('暂无歌词')
        : state.lyrics
          ? ui('隐藏歌词')
          : ui('显示歌词')) +
    '</button></div>'
  );
}
function player(t, compact = false) {
  const loved = state.favorites.includes(t.id);
  return (
    '<div class="player ' +
    (compact ? 'compact' : '') +
    '"><div class="player-art">' +
    renderArt(t) +
    '<span>' +
    icon('audio-lines') +
    ' ' +
    (state.original ? labelVoice(t) : ui('伴奏')) +
    '</span></div>' +
    (compact
      ? ''
      : `<button class="intro" data-do="intro" id="intro" hidden>${ui('跳过前奏 ')}` +
        icon('skip-forward') +
        '</button>') +
    '<div class="playing-name"><div class="songtext"><strong>' +
    html(songTitle(t)) +
    '</strong><small>' +
    html(t.artist) +
    '</small></div>' +
    (t.source === 'online'
      ? ''
      : btn(
          'favorite',
          loved ? ui('取消收藏') : ui('收藏', 'Save'),
          'heart',
          loved ? 'loved' : '',
          ids(t.id),
        )) +
    '</div>' +
    progress(t) +
    transport(t) +
    (t.source === 'online' ? '' : quickControls(t)) +
    '</div>'
  );
}
function healthInfo() {
  return !state.online
    ? playerLink()
    : ['blocked', 'error', 'stall'].includes(state.health)
      ? '<p class="feedback">' +
        {
          blocked: ui('请在电视上按确认键，开启声音。'),
          error: ui('请在电视上重试，或切到下一首。'),
          stall: ui('电视正在缓冲，请稍候。'),
        }[state.health] +
        '</p>'
      : '';
}
function controlView() {
  const t = state.current;
  if (!t)
    return (
      head(ui('播放控制')) +
      empty('disc-3', ui('先点一首歌'), ui('开始后可以拖动进度、切换原唱和调整歌词。')) +
      playerLink()
    );
  if (t.source === 'online')
    return (
      head(ui('播放控制'), statusText()) +
      healthInfo() +
      '<div class="controls">' +
      player(t) +
      `<section class="tuning"><div class="tune"><h3>${ui('在线伴奏')}</h3><p>${ui('歌词在画面里，进度为估算。请用电视调音量。若画面停住，可重唱或切歌。')}</p></div>` +
      tuningActions(t) +
      '</section></div>'
    );
  loadSongInfo(t);
  return (
    head(ui('播放控制'), state.online ? statusText() : ui('电视未连接')) +
    healthInfo() +
    '<div class="controls">' +
    player(t) +
    `<section class="tuning"><div class="tune"><h3>${ui('播放音量')}</h3><div class="vol">` +
    icon(state.volume ? 'volume-2' : 'volume-x') +
    slider('volume', ui('播放音量'), 0, 1, 0.01, state.volume) +
    '<span id="volume">' +
    Math.round(state.volume * 100) +
    '%</span></div></div>' +
    (t.lyrics
      ? `<div class="tune"><div class="offset-title"><h3>${ui('歌词时间')}</h3><button class="opt" data-do="reset">${ui('重置')}</button></div><p id="syncInfo">` +
        html(songInfo[t.id] || ui('读取时间轴…')) +
        '</p><div class="adjust"><button data-do="earlier">' +
        icon('minus') +
        `${ui('提前')}</button><b id="offset">` +
        offsetLabel(state.offset) +
        '</b><button data-do="later">' +
        icon('plus') +
        `${ui('延后')}</button></div>` +
        slider('offset', ui('歌词偏移秒数'), -90, 90, 0.2, state.offset) +
        `<p>${ui('每次微调 0.2 秒，拖动可大幅调整。自动记住这版歌词。')}</p></div>`
      : `<div class="tune"><h3>${ui('歌词')}</h3><p>` +
        (t.embedded
          ? ui('这个版本的歌词在画面里，不能单独调整。')
          : ui('没有找到这个版本的同步歌词，可在歌曲详情里换版。')) +
        '</p></div>') +
    tuningActions(t) +
    `<button class="lookup" data-do="now-options">${ui('歌曲详情')}` +
    icon('chevron-right') +
    '</button></section></div>'
  );
}
function offsetLabel(t) {
  return (t > 0 ? '+' : '') + Number(t).toFixed(1) + ui(' 秒');
}
async function loadSongInfo(t) {
  if (!t.lyrics || songInfo[t.id]) return;
  songInfo[t.id] = ui('读取时间轴…');
  try {
    const v = await api('lyrics/' + t.id, null, 12000);
    songInfo[t.id] = v.edits?.length
      ? ui('已校准 ') + v.edits.length + ui(' 句。其余歌词沿用原时间。')
      : ui(v.note) || ui('按这个版本的时间轴显示');

    if (v.lines?.length) starts.set(t.id, v.lines[0].start);
    tick();
  } catch (e) {
    songInfo[t.id] = ui('暂时无法读取歌词');
  }
  if (state.current?.id === t.id && $('syncInfo')) $('syncInfo').textContent = songInfo[t.id];
}
function railView() {
  const t = state.current;
  return (
    '<div class="railbox">' +
    head(localDisplay(base) ? ui('本机播放') : ui('客厅播放'), t ? ui('控制台') : '', t ? 'control' : '') +
    (t
      ? player(t, true) +
        healthInfo() +
        head(ui('接下来'), state.queue.length + ui(' 首'), 'queue') +
        (state.queue.length
          ? rows(state.queue.slice(0, 4), 'mini')
          : `<p class="muted">${ui('还没有下一首')}</p>`)
      : pairBlock() +
        '<div class="upcoming">' +
        icon('list-music') +
        `<span>${ui('等待点歌')}</span></div>`) +
    '</div>'
  );
}
function miniView() {
  const t = state.current;
  if (!t)
    return state.jobs.length && page !== 'queue' && page !== 'find'
      ? navlink(
          'queue',
          state.jobs.some((t) => !t.failed) ? ui('歌曲准备中') : ui('有歌曲暂不可用'),
          'list-music',
          'job-strip',
        )
      : '';
  const label = state.paused
    ? ui('已暂停')
    : !state.online
      ? localDisplay(base)
        ? ui('等待播放页连接')
        : ui('等待电视连接')
      : state.original
        ? labelVoice(t)
        : ui('伴奏');
  return (
    '<div class="mini-inner"><a href="#control"><div class="thumb">' +
    renderArt(t) +
    '</div><div class="songtext"><strong>' +
    html(songTitle(t)) +
    '</strong><small>' +
    html(t.artist) +
    ' · ' +
    label +
    '</small></div></a>' +
    transport(t, true) +
    '<i id="miniFill"></i></div>'
  );
}
function render() {
  if (!state) return;
  const total = state.queue.length + (state.current ? 1 : 0) + state.jobs.length;
  const code = ['find', 'mix', 'recent'].includes(page) ? 'home' : page === 'history' ? 'likes' : page;
  const menu = navigation
    .map(
      ([k, svg, label]) =>
        '<a href="#' +
        k +
        '"' +
        (code === k ? ' aria-current="page"' : '') +
        '>' +
        icon(svg) +
        '<span>' +
        ui(label) +
        '</span>' +
        (k === 'queue' && total ? '<b>' + total + '</b>' : '') +
        '</a>',
    )
    .join('');
  $('side').innerHTML = $('bottom').innerHTML = menu;
  $('extras').innerHTML =
    `<small>${ui('我的音乐')}</small>` +
    navlink('history', ui('最近唱过'), 'history') +
    ticketButton() +
    `<small>${ui('精选歌单')}</small>` +
    shelfIds()
      .map(
        (i) => '<a href="#mix/' + i + '"><i class="' + shelf(i).design + '"></i>' + shelf(i).title + '</a>',
      )
      .join('');
  $('pairSide').innerHTML = localDisplay(base)
    ? icon('monitor-play') + ui('播放设置')
    : icon('qr-code') + ui('扫码加入');
  const scr =
    '<i class="' + (state.online && !offline ? 'on' : '') + '"></i>' + html(statusText()) + icon('tv');
  $('room').innerHTML = $('connect').innerHTML = scr;
  document.body.classList.toggle('finding', page === 'find');
  document.body.classList.toggle(
    'has-mini',
    !!state.current || (!!state.jobs.length && !['queue', 'find'].includes(page)),
  );
  document.body.classList.toggle('controller', page === 'control');
  $('cancel').hidden = page !== 'find';
  $('clear').hidden = !$('query').value;
  const mixPos = $('mixes')?.scrollLeft || 0,
    railPos = $('rail').scrollTop;
  chosen = [];
  let body;
  if (page === 'find') body = searchView();
  else if (page === 'recent') {
    const list = recentSongs();
    body =
      linkBack() +
      head(ui('最近加入'), list.length + ui(' 首')) +
      (list.length ? rows(list) : empty('music', ui('还没有新歌'), ui('点过的新歌准备好后会保存在这里。')));
  } else if (page === 'mix') {
    const i = shelfIds().includes(+param) ? +param : (shelfIds()[0] ?? 0);
    body =
      linkBack() +
      hero(i, true) +
      (i === 3 ? credits() : '') +
      (songsFor(i).length ? head(ui('歌单曲目')) + rows(songsFor(i)) : '') +
      (i === 1 && sourceStatus.enabled
        ? head(ui('更多粤语歌')) +
          rows(
            albums[1].extra.map(([artist, title]) => ({
              title,
              artist,
              lang: '粤语',
            })),
          )
        : '') +
      (i === 3 && openSongs.length ? head(ui('英文伴奏')) + openRows(openSongs) : '');
  } else if (page === 'library') body = localView();
  else if (page === 'history' || page === 'likes') {
    const hist = page === 'history',
      list = (hist ? state.history : state.favorites).map(getSong).filter(Boolean);
    body =
      head(
        hist ? ui('最近唱过') : ui('我的收藏'),
        hist ? ui('收藏') : ui('最近唱过'),
        hist ? 'likes' : 'history',
      ) +
      (list.length
        ? rows(list)
        : empty(
            hist ? 'history' : 'heart',
            hist ? ui('还没有播放记录') : ui('收藏想唱的歌'),
            hist ? ui('唱完或切歌后会自动留在这里。') : ui('点击歌曲旁的爱心，下次就能直接点唱。'),
          ));
  } else if (page === 'queue') body = queueView();
  else if (page === 'control') body = controlView();
  else body = homeView();
  $('view').innerHTML = body;
  $('rail').innerHTML = railView();
  $('mini').innerHTML = miniView();
  if ($('mixes')) $('mixes').scrollLeft = mixPos;
  $('rail').scrollTop = railPos;
  tick();
}
function tick() {
  caretTick();
  if (!state?.current || dragging) return;
  const entry = starts.get(state.current.id);
  if ($('intro')) $('intro').hidden = !entry || state.pos > entry + state.offset - 7;
  document.querySelectorAll('input[data-role=seek]').forEach((input) => {
    input.value = state.pos;
    styleSlider(input);
  });
  document.querySelectorAll('.at').forEach((el) => (el.textContent = clock(state.pos)));
  if ($('miniFill')) $('miniFill').style.width = (100 * state.pos) / (state.current.duration || 1) + '%';
}
function styleSlider(input) {
  input.style.setProperty(
    '--level',
    (100 * (+input.value - Number(input.min))) / (+input.max - Number(input.min)) + '%',
  );
}
function update(next) {
  if (state && next.seq < state.seq) return;
  if (next.current && (state?.current?.key !== next.current.key || state?.timing !== next.timing)) {
    const id = next.current.id;
    delete songInfo[id];
    starts.delete(id);
  }
  const reportsChanged = state && JSON.stringify(state.flagged) !== JSON.stringify(next.flagged);
  state = next;
  const { pos, seq, ...rest } = next;
  const token = JSON.stringify(rest);
  if (recentState !== token && !dragging) {
    recentState = token;
    render();
  } else tick();
  if ((reportsChanged || next.version !== haveVersion) && !libraryLoading) loadLibrary();
}
function connection(ok) {
  if (offline === !ok) return;
  offline = !ok;
  $('notice').hidden = ok;
  if (state) render();
}
async function loadLibrary() {
  libraryLoading = true;
  try {
    const data = await api('library');
    library = data.items;
    importFolder = data.importFolder || 'EchoKTV';
    importSetting = data.importSetting === 'ECHO_RUST_MEDIA' ? 'ECHO_RUST_MEDIA' : 'ECHO_MEDIA';
    sourceStatus = data.source || { enabled: true };
    instantPicks = data.instantPicks || [];
    openSongs = data.openSongs || [];
    practice = data.practice;
    byId.clear();
    for (const item of library) byId.set(item.id, item);
    base = data.base;
    stats = data.stats;
    haveVersion = data.version;
    if (state) {
      if (page === 'find' && $('query').value.trim()) searchNow();
      else render();
    }
  } catch (e) {
    connection(false);
  } finally {
    libraryLoading = false;
  }
}
let waiting = false,
  pending = 0;
async function poll() {
  if (waiting || pending || performance.now() < pausePollsUntil) return;
  const n = generation;
  waiting = true;
  try {
    const next = await api('state', null, 4300);
    if (n === generation) {
      storageNotice(false);
      connection(true);
      update(next);
    }
  } catch (e) {
    if (e.reason === 'storage_offline') storageNotice(true);
    connection(false);
  } finally {
    waiting = false;
  }
}
async function run(url, payload) {
  ++generation;
  ++pending;
  try {
    const next = await api(url, payload);
    update(next);
    connection(true);
    return true;
  } catch (e) {
    message(e.message);
    return false;
  } finally {
    --pending;
    if (!pending) poll();
  }
}
const command = (action, opts = {}) => run('command', { action, ...opts });
function here() {
  return location.hash.slice(1) || 'home';
}
function go(dest, replace = false) {
  if (replace) history.replaceState(null, '', '#' + dest);
  else if (here() !== dest) {
    location.hash = dest;
    return;
  }
  route();
}
function route() {
  if (!$('overlay').hidden) closeSheet();
  clearTimeout(debounce);
  ++searchToken;
  const parts = here().split('/');
  page = parts[0];
  try {
    param = decodeURIComponent(parts.slice(1).join('/'));
  } catch (e) {
    param = '';
  }
  window.scrollTo(0, 0);
  $('query').value = page === 'find' ? param : '';
  if (page === 'find') searchNow();
  else {
    $('query').blur();
    render();
  }
}
function focusSearch() {
  if (page === 'find') return;
  history.pushState(null, '', '#find');
  page = 'find';
  param = '';
  window.scrollTo(0, 0);
  searchRows = [];
  readyMatches = null;
  incomingMatches = [];
  searching = false;
  render();
}
function searchNow() {
  const q = $('query').value.trim(),
    mine = ++searchToken;
  $('toast').hidden = true;
  clearTimeout(debounce);
  searchRows = [];
  readyMatches = null;
  incomingMatches = [];
  searchError = false;
  searching = !!q;
  render();
  if (!q) return;
  debounce = setTimeout(async () => {
    try {
      const data = await api('search?q=' + encodeURIComponent(q), null, 12000);
      if (mine === searchToken) {
        searchRows = data.items;
        readyMatches = data.local ?? null;
        incomingMatches = data.incoming || [];
      }
    } catch (e) {
      if (mine === searchToken) searchError = true;
    } finally {
      if (mine === searchToken) {
        searching = false;
        render();
      }
    }
  }, 165);
}
function showJoin() {
  if (localDisplay(base)) {
    showSheet(
      ui('在本机播放'),
      `<div class="setup"><p>${ui('在这个页面点歌，另一个标签页显示歌词。听不到声音时，在播放页按一次「开始播放」。')}</p>` +
        '<a class="pill primary" href="/tv" target="_blank" rel="noopener">' +
        icon('monitor-play') +
        `${ui('打开播放页')}</a><h3>${ui('想用手机和电视？')}</h3>` +
        `<p>${ui('当前仅限本机访问。在家中可信的 Wi-Fi 下，停止服务后去掉启动命令里的 ')}<code>--local</code>${ui(' 并重新启动，就能扫码加入。')}</p></div>`,
    );
    return;
  }
  const addr = base + '/tv';
  showSheet(
    ui('连接客厅电视'),
    `<div class="setup"><div><img src="/qr.png" alt="${ui('手机点歌二维码')}"><b>${ui('手机扫码点歌')}</b><small>` +
      html(base) +
      '</small></div>' +
      `<h3>${ui('在电视浏览器中打开')}</h3><div class="url">` +
      html(addr) +
      `</div><p>${ui('电视、手机和 Mac 连同一个 Wi-Fi。按遥控器确认键进入全屏，出现声音提示时再按一次。')}</p>` +
      `<p>${ui('想用电脑播放，也可以在这台设备上打开播放页。只有一个屏幕会出声。')}</p><a class="pill primary" href="/tv" target="_blank" rel="noopener">` +
      icon('monitor-play') +
      `${ui('在本机打开播放页')}</a></div>`,
  );
}
function showInfo(item) {
  if (!item) return;
  detailTrack = item;
  const local = getSong(item.id),
    t = local || item;
  const fav = state.favorites.includes(t.id),
    queued = isQueued(t.id);
  showSheet(
    ui('歌曲详情'),
    '<div class="detail-head"><div class="thumb">' +
      renderArt(t) +
      '</div><div class="songtext"><strong>' +
      html(songTitle(t)) +
      '</strong><small>' +
      html(t.artist) +
      ' · ' +
      clock(t.duration) +
      '</small><small>' +
      (t.kind === '伴奏' ? ui('纯伴奏') : labelVoice(t) + ui(' / 伴奏')) +
      (t.embedded ? ui(' · 画面内嵌歌词') : t.lyrics ? ui(' · 同步歌词') : ui(' · 暂无同步歌词')) +
      '</small></div></div>' +
      (t.screenText
        ? `<p class="fine">${ui('画面文字可能是')}` +
          html(t.screenText) +
          `${ui('。演唱语言和歌手需听辨。')}</p>`
        : '') +
      (classic(t) ? credits() : '') +
      '<div class="actions"><button data-do="' +
      (queued ? 'queued' : 'add') +
      '"' +
      ids(t.id) +
      '>' +
      icon(queued ? 'list-music' : 'plus') +
      (queued ? ui('查看已点') : ui('加入已点')) +
      '</button>' +
      '<button data-do="favorite"' +
      ids(t.id) +
      '>' +
      icon('heart', fav) +
      (fav ? ui('取消收藏') : ui('加入收藏')) +
      '</button>' +
      '<button data-do="feedback"' +
      ids(t.id) +
      '>' +
      icon('circle-alert') +
      `${ui('歌曲报错')}</button>` +
      '<button data-do="alternatives">' +
      icon('disc-3') +
      `${ui('找其他版本')}</button><a href="#find/` +
      encodeURIComponent(t.artist) +
      '">' +
      icon('user-round') +
      ui('更多 ') +
      html(t.artist) +
      `${ui(' 的歌')}</a></div>`,
  );
}
function editionRow(v, i) {
  const exists = byId.has(v.id);
  const label = v.embedded && v.kind === '歌词版' ? ui('动态歌词') : ui(v.kind);
  const hint = exists
    ? ui('本地已有')
    : v.confidence === 'high'
      ? ui('歌手匹配')
      : /语种|越文/.test(v.reason || '')
        ? ui(v.reason)
        : '';
  return `<button class="version edition" data-do="choose" data-at="${i}">
    <div><strong>${html(label)}<span>${html(v.duration || ui('时长未知'))}</span></strong>
    <small>${html(v.title)}</small>
    ${hint ? '<small class="edition-note">' + html(hint) + '</small>' : ''}
    </div>${icon(exists ? 'plus' : 'chevron-right')}</button>`;
}

async function versions(item, lookup = false, pick = false) {
  if (!item?.title) return;
  const seq = ++pickerSeq;
  originTrack = item;
  candidates = [];
  const name = `<div class="version-name"><b>${html(item.title)}</b> ${html(subtxt(item))}</div>`;
  const expand = lookup || (!!item.id && !item.failed);
  showSheet(
    ui('正在找歌'),
    name + '<div class="loading">' + icon('loader-circle') + `${ui('正在匹配歌手和版本…')}</div>`,
  );
  try {
    const data = await api(
      'versions',
      {
        artist: item.artist || '',
        title: item.title,
        lang: item.lang || '',
        smart: true,
        expand,
      },
      55000,
    );
    if (seq !== pickerSeq) return;
    sourceStatus = data.source || sourceStatus;
    const ready = (data.ready || []).filter((id) => id !== item.id && !flagged(id));
    const incoming = data.incoming || [],
      free = data.openSongs || [];
    candidates = data.items.filter((v) => v.id !== item.id && !v.flagged && !flagged(v.id));
    if (pick && !lookup) {
      if (ready.length === 1) {
        if (item.failed) await replaceFailure(ready[0], item.id);
        else await add(ready[0]);
        if (seq !== pickerSeq) return;
      }
      if (!ready.length && incoming.length === 1) {
        const t = incoming[0];
        await prepare(t.id, false, '', 'inbox', t.replaces || '');
        if (seq !== pickerSeq) return;
      }
      if (!ready.length && !incoming.length && free.length === 1) {
        await prepare(free[0].id, false, '', 'open');
        if (seq !== pickerSeq) return;
      }
      // A confident match is still a recording the user must approve.
      if (!ready.length && !incoming.length && !free.length && candidates[0]?.confidence === 'high')
        return versionPanel(candidates[0]);
    }
    const local = ready
      .map(getSong)
      .filter(Boolean)
      .map(
        (t) =>
          `<button class="version" data-do="add"${ids(t.id)}${item.failed ? ' data-job="' + html(item.id) + '"' : ''}>
       <div><strong>${html(songTitle(t))}</strong><small>${html(t.artist)}${ui(' · 本地可唱 · ')}${html(ui(t.kind))}</small></div>${icon('plus')}</button>`,
      )
      .join('');
    const choices = local + incomingRows(incoming) + openRows(free) + candidates.map(editionRow).join('');
    const more =
      !expand && choices && sourceStatus.enabled && !candidates.length
        ? '<button class="lookup" data-do="more-online">' +
          icon('search') +
          ui('查找更多版本') +
          icon('arrow-right') +
          '</button>'
        : '';
    const options =
      '<div class="version-actions">' +
      (!ready.length ? rememberButton(item) : '') +
      `<button class="opt" data-do="storage">${ui('导入已有文件')}</button></div>`;
    const emptyText = data.unavailable
      ? ui('暂时没找到可用版本，可以先点别的歌。')
      : ui('可以先记在补歌单里，找到合适的版本再唱。');
    showSheet(
      choices ? ui('选择版本') : ui('这首暂时唱不了'),
      name +
        (choices
          ? '<div class="choices">' + choices + '</div>' + more
          : '<p class="fine">' + emptyText + '</p>') +
        options,
    );
  } catch (e) {
    if (seq === pickerSeq)
      showSheet(
        ui('暂时没找到'),
        name +
          '<p class="fine">' +
          html(e.message) +
          '</p><div class="version-actions">' +
          rememberButton(item) +
          `<button class="opt" data-do="redo">${ui('重新查找')}</button></div>`,
      );
  }
}

async function singTrack(t) {
  if (!t) return;
  if (t.id && !flagged(t.id) && getSong(t.id)) {
    await add(t.id);
    return;
  }
  const key = identity(t);
  const job = requestFor(t);
  if (pendingPicks.has(key) || (job && !job.failed)) return;
  const minutes = job?.retryMinutes || state.onlineWait;
  if (minutes && needsOnline(t)) {
    message(ui('约 ') + minutes + ui(' 分钟后可重试，先唱本地歌曲吧'));
    return;
  }
  if (!sourceStatus.enabled && needsOnline(t)) {
    originTrack = t;
    showSheet(
      ui('这首暂不可用'),
      '<p class="fine">' + html(t.title + ' · ' + t.artist) + '</p>' + rememberButton(t),
    );
    return;
  }
  const fromPanel = !$('overlay').hidden;
  if (fromPanel) closeSheet();
  pendingPicks.add(key);
  render();
  try {
    if (
      (await run('sing', {
        artist: t.artist,
        title: t.title,
        lang: t.lang || '',
      })) &&
      fromPanel
    ) {
      const queued = [state.current, ...state.queue].some(
        (song) => song && (t.ready?.includes(song.id) || identity(song) === key),
      );
      message(
        ui('《') +
          t.title +
          ui('》') +
          (queued ? ui('已点', 'Queued') : requestFor(t)?.failed ? ui('暂不可用') : ui('准备中')),
      );
    }
  } finally {
    pendingPicks.delete(key);
    render();
  }
}

async function prepare(id, discard = false, choice = '', source = '', replaces = '') {
  if (await run('prepare', { id, discard, choice, source, replaces })) {
    closeSheet();
    if (!discard) message(isQueued(id) ? ui('已点', 'Queued') : ui('准备中'));
  }
}
async function add(id, confirmed = false) {
  if (!id) return;
  if (!confirmed && flagged(id)) {
    const t = getSong(id);
    detailTrack = t;
    showSheet(
      ui('这个版本待核对'),
      '<p class="fine">' +
        ui('《') +
        html(songTitle(t)) +
        `${ui('》的歌手、语种或版本可能有误，请先核对。')}</p><div class="actions"><button data-do="alternatives">${ui('找其他版本')}</button><button data-do="journal">${ui('查看修复记录')}</button><button data-do="add-marked"` +
        ids(id) +
        `>${ui('仍然点这版')}</button></div>`,
    );
    return;
  }
  if (isQueued(id)) {
    closeSheet();
    message(ui('已经点过这首歌了'));
    return;
  }
  // A local search hit may still have a failed catalog request. Resolve the
  // same request as its home tile without changing a chosen recording.
  if (!confirmed) {
    const pick = instantPicks.find(
      (t) => t.ready?.length === 1 && t.ready[0] === id && requestFor(t)?.failed,
    );
    if (pick) return singTrack(pick);
  }
  if (await command('add', { id, confirmed })) {
    closeSheet();
    message(
      ui('已点《') +
        (getSong(id)?.title || ui('歌曲')) +
        ui('》') +
        (state.online ? '' : ui(' · 等待电视连接')),
    );
  }
}
let lastSkip = 0;
async function action(b) {
  const k = b.dataset.do,
    id = b.dataset.id,
    t = chosen[Number(b.dataset.idx)],
    now = state?.current;
  const key = now?.key;
  if (k === 'close') {
    closeSheet();
    return;
  }
  if (k === 'clear') {
    $('query').value = '';
    $('query').focus();
    history.replaceState(null, '', '#find');
    searchNow();
    return;
  }
  if (k === 'cancel') {
    go('home', true);
    return;
  }
  if (k === 'back') {
    go('home');
    return;
  }
  if (k === 'join') {
    showJoin();
    return;
  }
  if (k === 'practice' && practice && state && !b.disabled) {
    b.disabled = true;
    if (localDisplay(base) && !state.online) window.open('/tv', '_blank', 'noopener');
    try {
      await prepare(practice.id, false, '', 'practice');
    } finally {
      b.disabled = false;
    }
    return;
  }
  if (await careAction(k, b)) return;
  if (k === 'rescan') {
    b.disabled = true;
    try {
      await api('rescan', {}, 40000);
      await loadLibrary();
      closeSheet();
      message(ui('已更新 · ') + library.length + ui(' 首可唱'));
    } finally {
      b.disabled = false;
    }
    return;
  }
  if (!state) {
    message(ui('等待连接 Mac'));
    return;
  }
  if (k === 'stream-info') {
    message(t.title + ' · ' + t.artist + ui(' · 在线伴奏'));
    return;
  }
  if (k === 'info' || k === 'now-options') {
    if ((k === 'info' ? t : now)?.source === 'online') return go('control');
    showInfo(k === 'info' ? t : now);
    return;
  }
  if (k === 'sing' || k === 'pick') {
    await singTrack(t);
    return;
  }
  if (k === 'alternatives') {
    versions(detailTrack);
    return;
  }
  if (k === 'redo' || k === 'more-online') {
    versions(originTrack, true);
    return;
  }
  if (k === 'choose') {
    const v = candidates[Number(b.dataset.at)];
    if (v) {
      b.disabled = true;
      if (getSong(v.id)) {
        if (originTrack.failed) await replaceFailure(v.id, originTrack.id);
        else await add(v.id);
      } else versionPanel(v);
      b.disabled = false;
    }
    return;
  }
  if (k === 'use-local' || (k === 'add' && b.dataset.job)) {
    await replaceFailure(id, b.dataset.job);
    return;
  }
  if (k === 'retry' || k === 'discard') {
    const task = state.jobs.find((j) => j.id === id);
    if (k === 'retry' && task?.source === 'auto') await singTrack(task);
    else await prepare(id, k === 'discard');
    return;
  }
  if (k === 'switch') {
    versions(
      state.jobs.find((x) => x.id === id),
      false,
      true,
    );
    return;
  }
  if (k === 'queued') {
    closeSheet();
    go('queue');
    return;
  }
  if (k === 'add') {
    await add(id);
    return;
  }
  if (k === 'favorite') {
    const value = !state.favorites.includes(id);
    if (await command('favorite', { id, value })) {
      closeSheet();
      message(value ? ui('已加入收藏') : ui('已取消收藏'));
    }
    return;
  }
  if (k === 'top' || k === 'remove') {
    if (await command(k, { key: id })) message(k === 'top' ? ui('已移到下一首') : ui('已从队列移除'));
    return;
  }
  if (k === 'lyrics') {
    await command('lyrics', { value: !state.lyrics });
    return;
  }
  if (!now) return;
  if (k === 'intro') {
    const start = starts.get(now.id);
    if (start && start + state.offset > state.pos + 6)
      await command('seek', {
        key,
        value: Math.max(0, start + state.offset - 4),
      });
    return;
  }
  if (k === 'skip') {
    if (Date.now() - lastSkip < 650) return;
    lastSkip = Date.now();
    if (await command(k, { key }))
      message(state.current ? ui('下一首 · ') + state.current.title : ui('已结束播放'));
  } else if (k === 'pause') await command(k, { key, value: !state.paused });
  else if (k === 'original') await command(k, { key, value: !state.original });
  else if (k === 'restart') {
    if (await command(k, { key })) message(ui('已从头播放'));
  } else if (k === 'earlier' || k === 'later' || k === 'reset') {
    if (k === 'reset') await command('offset', { key, value: 0 });
    else
      await command('fix', {
        id: now.id,
        key,
        base: state.offset,
        expected: state.repairToken,
        mode: k === 'earlier' ? 'late' : 'early',
      });
  }
}
document.addEventListener('click', (e) => {
  const b = e.target.closest('[data-do]');
  if (b) {
    e.preventDefault();
    action(b).catch((err) => message(err.message));
  } else if (e.target.closest('#sheet a')) closeSheet();
});
$('magnify').innerHTML = icon('search');
$('clear').innerHTML = icon('circle-x');
$('query').addEventListener('focus', focusSearch);
$('query').addEventListener('input', (e) => {
  focusSearch();
  history.replaceState(null, '', '#find/' + encodeURIComponent(e.target.value));
  window.scrollTo(0, 0);
  searchNow();
});
$('search').onsubmit = (e) => {
  e.preventDefault();
  if (!document.querySelector('#query').value.trim()) {
    $('query').focus();
    return;
  }
  focusSearch();
  $('query').blur();
  searchNow();
};
window.addEventListener('hashchange', route);
document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') {
    if (!$('overlay').hidden) closeSheet();
    else if (page === 'find') go('home', true);
  }
  if (e.key === 'Tab' && !$('overlay').hidden) {
    const focusable = Array.from($('sheet').querySelectorAll('button:not(:disabled),a[href],textarea'));
    if (e.shiftKey && (active() === focusable[0] || active() === $('sheet'))) {
      focusable.at(-1)?.focus();
      e.preventDefault();
    }
    if (!e.shiftKey && active() === focusable.at(-1)) {
      focusable[0]?.focus();
      e.preventDefault();
    }
  }
});
document.addEventListener('input', (e) => {
  const input = e.target,
    k = input.dataset.role;
  if (!k) return;
  if (!dragging) dragging = { key: state.current?.key, input };
  styleSlider(input);
  if (k === 'seek') input.parentNode.querySelector('.at').textContent = clock(+input.value);
  if (k === 'volume') $('volume').textContent = Math.round(input.value * 100) + '%';
  if (k === 'offset') $('offset').textContent = offsetLabel(+input.value);
});
async function commitSlider(input) {
  if (!dragging || dragging.input !== input) return;
  const { key } = dragging;
  const action = input.dataset.role,
    value = +input.value;
  dragging = false;
  if (!(await command(action, { key, value }))) render();
}
// WebKit may hand a range to its native touch handler after emitting input.
// That cancels the pointer, but only touchcancel cancels the finger gesture.
let touchedSlider = null;
document.addEventListener('touchstart', (e) => {
  touchedSlider = e.target instanceof HTMLInputElement && e.target.type === 'range' ? e.target : null;
});
document.addEventListener('change', (e) => commitSlider(e.target));
for (const end of ['pointerup', 'touchend']) {
  document.addEventListener(
    end,
    (e) => {
      const moved = dragging;
      if (end === 'touchend') touchedSlider = null;
      if (!moved) return;
      if (end === 'pointerup' && e.pointerType === 'touch' && moved.input === touchedSlider) return;
      setTimeout(() => {
        if (dragging === moved) commitSlider(moved.input);
      }, 0);
    },
    true,
  );
}
function cancelSlider() {
  touchedSlider = null;
  dragging = false;
  tick();
}
document.addEventListener('touchcancel', cancelSlider);
document.addEventListener('pointercancel', (e) => {
  if (e.pointerType === 'touch' && e.target === touchedSlider) return;
  cancelSlider();
});
document.addEventListener('visibilitychange', () => {
  if (!document.hidden) poll();
});
window.addEventListener('online', poll);
initLanguage(() => {
  songInfo = {};
  render();
});
route();
loadLibrary();
poll();
setInterval(() => {
  if (!document.hidden) poll();
}, 1250);
