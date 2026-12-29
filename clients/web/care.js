'use strict';
let openSongs = [],
  importFolder = 'EchoKTV',
  importSetting = 'ECHO_MEDIA',
  sourceStatus = { enabled: true },
  reportTarget = null,
  alignment = null,
  versionFocus = null;

const categories = {
  language: '语种不对',
  singer: '歌手不对',
  wrong: '点错版本',
  words: '歌词有误',
  early: '歌词太早',
  late: '歌词太晚',
  drift: '越唱越偏',
  vocals: '伴奏有人声',
  playback: '无法播放',
  other: '其他问题',
};
const english = (t) =>
  t.lang === '英语' || (/^[^一-鿿]*[a-z]/i.test(t.title) && !/[一-鿿]/.test(t.title + t.artist));
const flagged = (id) => state?.flagged?.includes(id);
const classic = (t) => t.source === 'open' || getSong(t.id)?.source === 'open';
const xlink = (url, caption, style = '') =>
  `<a class="${style}" rel="noreferrer noopener" target="_blank" href="${html(url)}">${html(caption)} ${icon('arrow-up-right')}</a>`;
function credits() {
  return `<p class="source-credit">${ui('编曲、录音与歌词时间由 ')}${xlink('https://rocketkaraoke.com/songs/', 'RocketKaraoke')}${ui(' 提供，按 ')}${xlink('https://creativecommons.org/licenses/by/4.0/', 'CC BY 4.0')}${ui(' 使用。回声将伴奏转换为电视视频，并按行时间估算扫字进度。')}</p>`;
}
function sourceAction(t) {
  const task = state.jobs.find((j) => j.id === t.id);
  if (!task) return icon('plus');
  return '<span class="pending-label">' + (task.failed ? ui('重试') : ui('准备中')) + '</span>';
}
function openRows(list) {
  return list
    .map(
      (t) =>
        `<button class="version" data-do="open-song"${ids(t.id)}><div><strong>${html(t.title)}</strong><small>${ui('英文伴奏 · 同步歌词')}</small></div>${sourceAction(t)}</button>`,
    )
    .join('');
}
function ticketButton() {
  return `<button class="report-link" data-do="journal">${icon('history')}${ui('修复记录')}${state.openReports ? `<b>${state.openReports}</b>` : ''}${icon('chevron-right')}</button>`;
}
function tuningActions(t) {
  return `<div class="care-controls">${t.lyrics ? `<button data-do="calibrate">${icon('audio-lines')}${ui('按唱声对齐')}</button>${state.undoFix ? `<button data-do="unfix" data-fix="${html(state.repairToken || '')}"${ids(t.key)}>${icon('rotate-ccw')}${ui('撤销')}</button>` : ''}` : ''}<button data-do="feedback"${ids(t.id)}>${icon('circle-alert')}${ui('歌曲报错')}</button></div>`;
}
function libraryActions() {
  return `<div class="library-tools">${ticketButton()}<button class="report-link" data-do="wishes">${icon('list-music')}${ui('补歌单')}${state.wishCount ? '<b>' + state.wishCount + '</b>' : ''}${icon('chevron-right')}</button><button data-do="english">${icon('music-2')}${ui('英文点唱')}${icon('chevron-right')}</button></div>`;
}
function feedback(track) {
  const key = state.current?.id === track.id ? state.current.key : null;
  reportTarget = { id: track.id, key, category: '', position: key ? state.pos : null };
  showSheet(
    ui('歌曲报错'),
    `<b class="work-title">${html(track.title)}</b><p class="fine">${html(track.artist)} · ${key ? ui('已记下 ') + clock(state.pos) : ui('这个本地版本')}</p>
 <div class="issue-tags">${Object.entries(categories)
   .map(([k, v]) => `<button data-do="choose-issue" data-value="${k}" aria-pressed="false">${ui(v)}</button>`)
   .join('')}</div>
 <textarea id="issueNote" maxlength="240" aria-label="${ui('补充说明')}" placeholder="${ui('补充说明（选填），例如第二段副歌太早')}"></textarea>
 <p class="fine">${ui('只保存在家里的 Mac。歌手、语种和版本报错后，这一版会标为「待核对」，直到你确认修复。')}</p>
 <button class="pill primary full-care" disabled data-do="file-issue">${ui('记录问题')}</button>
 ${key && track.lyrics ? `<button class="opt full-care" data-do="calibrate">${ui('歌词有偏差？现在校准')}</button>` : ''}`,
  );
}
async function journal() {
  const n = ++pickerSeq;
  showSheet(ui('修复记录'), `<p class="fine">${ui('正在读取本机记录…')}</p>`);
  const data = await api('reports');
  if (n !== pickerSeq) return;
  const pending = data.items.filter((r) => !r.resolved),
    resolved = data.items.filter((r) => r.resolved);
  const version = (r) =>
    [
      r.artist,
      r.id.startsWith('web:') ? ui('在线伴奏') : ui(getSong(r.id)?.kind) || ui('本地版本'),
      '#' + r.id.slice(-5),
    ]
      .map(html)
      .join(' · ');
  const card = (r) =>
    `<article class="ticket"><div class="row-of-two"><b>${html(r.title)}</b><em>${html(ui(categories[r.category] || '其他问题'))}</em></div><small>${version(r)} · ${r.pos != null ? clock(r.pos) + ' · ' : ''}${html(new Date(r.updated * 1000).toLocaleDateString(language))}</small>${r.note ? `<p>${html(r.note)}</p>` : ''}<div class="ticket-buttons">${!r.resolved && getSong(r.id) ? `<button data-do="replace-song"${ids(r.id)}>${ui('找其他版本')}</button>` : ''}<button data-do="resolve" data-value="${!r.resolved}"${ids(r.token)}>${r.resolved ? ui('重新打开') : ui('标记已处理')}</button></div></article>`;
  const latest = data.repairs
    .map(
      (r) =>
        `<article class="ticket"><div class="row-of-two"><b>${html(r.title)}</b><em>${{ anchor: ui('整首对齐'), line: ui('单句校准'), drift: ui('前后两点校准'), clearDrift: ui('清除两点校准'), clearLines: ui('清除单句校准'), auto: ui('按人声校准'), undo: ui('已撤销'), early: ui('歌词已延后'), late: ui('歌词已提前') }[r.category] || ui('已微调')}</em></div><small>${version(r)} · ${clock(r.pos)}${ui(' · 全曲偏移 ')}${offsetLabel(r.offset)}</small></article>`,
    )
    .join('');
  showSheet(
    ui('修复记录'),
    `<p class="fine">${ui('当前有 ')}${pending.length}${ui(' 条待处理。报错和最近一次校准保存在本机，家人可以一起复核。')}</p>` +
      pending.map(card).join('') +
      (latest ? `<h3 class="care-label">${ui('各版本最近一次校准')}</h3>${latest}` : '') +
      (resolved.length ? `<h3 class="care-label">${ui('已处理')}</h3>${resolved.map(card).join('')}` : '') +
      (!data.items.length && !latest
        ? `<p class="ticket">${ui('发现唱错的版本？在歌曲详情或播放控制里点「歌曲报错」。')}</p>`
        : ''),
  );
}
function voiceStatus(ctx, status) {
  const box = $('voiceCheck');
  if (!box || alignment !== ctx || ctx.key !== state.current?.key) return;
  if (!status) {
    box.innerHTML = '';
    return;
  }
  if (status.phase === 'running') {
    box.innerHTML = `<p class="fine">${ui('Mac 正在本地核对人声。可以继续点歌，稍后在这里查看。')}</p>`;
    setTimeout(async () => {
      if (!box.isConnected || alignment !== ctx) return;
      try {
        voiceStatus(ctx, await api('audit/' + ctx.id));
      } catch {
        voiceStatus(ctx, status);
      }
    }, 2500);
  } else if (status.phase === 'done') {
    box.innerHTML = `<button class="suggest-fix" data-do="voice-result">${icon('waves')}${html(ui(status.message))}${icon('arrow-right')}</button>`;
  } else {
    box.innerHTML =
      (status.message ? `<p class="fine">${html(ui(status.message))}</p>` : '') +
      `<button class="opt" data-do="voice-open">${icon('waves')}${ui('用本机 AI 核对人声')}</button>`;
  }
}
async function calibrate(t) {
  if (!t?.lyrics) return;
  const n = ++pickerSeq,
    key = t.key,
    base = state.offset,
    timing = state.timing,
    repairToken = state.repairToken;
  showSheet(ui('按唱声对齐'), `<p class="fine">${ui('正在读取这版歌词…')}</p>`);
  const data = await api('lyrics/' + t.id, null, 20000);
  if (n !== pickerSeq) return;
  if (key !== state.current?.key) {
    closeSheet();
    return message(ui('已换歌，请重新校准'));
  }
  if (!data.lines?.length) {
    showSheet(
      ui('按唱声对齐'),
      `<p class="fine">${ui('暂时没有可调的歌词，请到歌曲详情里报错或换版。')}</p>`,
    );
    return;
  }
  if (base !== state.offset || timing !== state.timing || repairToken !== state.repairToken) {
    closeSheet();
    return message(ui('校准已更新，请重新打开'));
  }
  alignment = {
    id: t.id,
    key,
    base,
    mode: 'anchor',
    stamp: data.stamp,
    timing,
    repairToken,
    lines: data.lines,
    edits: data.edits || [],
    pair: [],
  };
  let next = data.lines.findIndex((r) => r.start + state.offset >= state.pos - 0.1);
  if (next < 0) next = data.lines.length - 1;
  if (
    next > 0 &&
    Math.abs(data.lines[next - 1].start + state.offset - state.pos) <
      Math.abs(data.lines[next].start + state.offset - state.pos)
  )
    next--;
  const hint = ui(data.quality?.reason || data.note || '');
  const estimated = data.suggestedOffset;
  const offer = Number.isFinite(estimated) && !state.offset;
  showSheet(
    ui('按唱声对齐'),
    `<div class="row-of-two"><b class="work-title">${html(t.title)}</b><span id="currentCue">${clock(state.pos)}</span></div>
 ${offer ? `<button class="suggest-fix" data-do="suggested">${icon('waves')}${ui('试用人声分析建议 · ')}${estimated > 0 ? ui('延后') : ui('提前')} ${Math.abs(estimated).toFixed(2)}${ui(' 秒')}${icon('arrow-right')}</button>` : `<p class="fine">${html(hint)}</p>`}
 ${data.quality?.anchors ? `<small class="anchor-count">${ui('已核对 ')}${data.quality.anchors}${ui(' 处人声起点')}</small>` : ''}
 ${data.audit && data.audit.phase !== 'done' ? '<div id="voiceCheck" aria-live="polite"></div>' : ''}
 <div class="line-kind"><button data-do="track-mode" aria-pressed="true">${ui('整首对齐')}</button><button data-do="line-mode" aria-pressed="false">${ui('只调一句')}</button>${data.lines.at(-1).start - data.lines[0].start >= 30 ? `<button data-do="drift-mode" aria-pressed="false">${ui('越唱越偏', 'Drift')}</button>` : ''}</div>
 <p class="fine" id="alignHint">${ui('听到一句的第一个字时，点下面那一行。整首歌词将一起移动。也可以暂停在第一个字再点。')}</p>
 <div id="cueTools" hidden><div class="cue-time"><button class="opt" data-do="pause" id="cuePlay">${state.paused ? ui('播放') : ui('暂停')}</button>${slider('seek', ui('校准时跳转进度'), 0, t.duration, 0.1, state.pos)}<span class="at">${clock(state.pos)}</span></div><div id="cuePair" aria-live="polite"></div></div>
 <div class="phrase-list">${data.lines.map((l, i) => `<button data-do="align" data-line="${i}" data-start="${l.start}" class="${i === next ? 'near' : ''}"><time>${clock(Math.max(0, l.start + state.offset))}</time><span>${html(l.text)}</span>${data.edits?.includes(i) ? icon('check') : icon('audio-lines')}</button>`).join('')}</div>
 <div class="row-of-two"><small>${ui('全曲偏移 ')}${offsetLabel(state.offset)}</small>${data.drift?.length ? `<button class="opt" data-do="clear-drift">${ui('清除两点校准')}</button>` : ''}${data.edits?.length ? `<button class="opt" data-do="clear-lines">${ui('清除单句校准')}</button>` : ''}${state.undoFix ? `<button class="opt" data-do="unfix" data-fix="${html(state.repairToken || '')}"${ids(t.key)}>${ui('撤销上次')}</button>` : ''}</div>`,
  );
  if ($('voiceCheck')) voiceStatus(alignment, data.audit);
  const list = document.querySelector('.phrase-list'),
    target = list.querySelector('.near');
  list.scrollTop = Math.max(0, target.offsetTop - (list.clientHeight - target.clientHeight) / 2);
}
function caretTick() {
  const el = $('currentCue');
  if (!el || !alignment || dragging || !state) return;
  if (alignment.key !== state.current?.key) {
    closeSheet();
    message(ui('已换歌，校准已关闭'));
    return;
  }
  if (
    alignment.timing !== state.timing ||
    alignment.base !== state.offset ||
    alignment.repairToken !== state.repairToken
  ) {
    closeSheet();
    message(ui('歌词校准已更新，请重新打开'));
    return;
  }
  el.textContent = clock(state.pos);
  if ($('cuePlay')) $('cuePlay').textContent = state.paused ? ui('播放') : ui('暂停');
}
function driftPanel() {
  const ctx = alignment;
  const picked = ctx.pair;
  const preview = picked.length === 2;
  for (const row of document.querySelectorAll('.phrase-list [data-do=align]')) {
    const i = Number(row.dataset.line);
    row.classList.toggle(
      'measured',
      picked.some((x) => x.line === i),
    );
    row.disabled = preview || ctx.edits.includes(i);
  }
  $('alignHint').textContent = preview
    ? ui('两句之间逐渐调整，前后沿用最近一句的偏移。应用后请听一下中段，遇到跳剪可撤销再单独调。')
    : picked.length
      ? ui('再点另一段的第一声。请与上句相隔至少 30 秒，可以拖动进度。')
      : ui('选靠前、靠后各一句，相隔至少 30 秒。听到第一声就点对应的那句。点完可先看结果。');
  $('cuePair').innerHTML =
    picked
      .map(({ pos, line }) => {
        const correction = pos - ctx.lines[line].start - ctx.base;
        const label =
          Math.abs(correction) < 0.005
            ? ui('不动')
            : (correction > 0 ? ui('延后 ') : ui('提前 ')) + Math.abs(correction).toFixed(2) + ui(' 秒');
        return `<div class="pair-cue"><span>${html(ctx.lines[line].text)}</span><b>${label}</b></div>`;
      })
      .join('') +
    (picked.length
      ? `<div class="pair-actions"><button class="opt" data-do="restart-pair">${ui('重新取点')}</button>${preview ? `<button class="pill primary" data-do="save-drift">${ui('应用两点校准')}</button>` : ''}</div>`
      : '');
  document.querySelector('.phrase-list').hidden = preview;
}
async function takeCue(b) {
  const ctx = alignment;
  if (ctx.sampling || ctx.pair.length >= 2 || ctx.key !== state.current?.key) return;
  const line = Number(b.dataset.line);
  if (ctx.pair.length && Math.abs(ctx.lines[line].start - ctx.lines[ctx.pair[0].line].start) < 30) {
    message(ui('请选更远的一句，至少相隔 30 秒'));
    return;
  }
  ctx.sampling = true;
  try {
    const pair = ctx.pair;
    const sample = await api('cue', { key: ctx.key, id: ctx.id });
    if (
      ctx !== alignment ||
      ctx.mode !== 'drift' ||
      pair !== ctx.pair ||
      !$('cuePair') ||
      ctx.key !== state.current?.key
    )
      return;
    const diff = sample.pos - ctx.base - ctx.lines[line].start;
    if (Math.abs(diff) > 6.01) {
      message(ui('时间相差很远，请核对歌词或先整首对齐'));
      return;
    }
    pair.push({ line, pos: sample.pos });
    driftPanel();
  } finally {
    ctx.sampling = false;
  }
}
async function saveEdit(b, mode) {
  const t = state.current;
  const ctx = alignment;
  if (!ctx || t?.key !== ctx.key || state.timing !== ctx.timing)
    return message(ui('状态已变化，请重新打开校准'));
  b.disabled = true;
  try {
    if (
      await command('fix', {
        key: ctx.key,
        id: ctx.id,
        base: ctx.base,
        expected: ctx.repairToken,
        mode,
        line: Number(b.dataset.line || 0),
        stamp: ctx.stamp,
        ...(mode === 'drift' ? { points: ctx.pair } : {}),
      })
    ) {
      closeSheet();
      message(
        mode === 'drift'
          ? ui('已按前后两次唱声校准，可撤销')
          : mode === 'clearDrift'
            ? ui('已清除两点校准')
            : mode === 'line'
              ? ui('已校准这一句，可撤销')
              : mode === 'clearLines'
                ? ui('已清除单句校准')
                : ui('已调整 · ') + offsetLabel(state.offset) + ui('，可撤销'),
      );
    }
  } finally {
    b.disabled = false;
  }
}
function rememberButton(item, job = false) {
  if (!item.artist || !item.title) return '';
  return (
    '<button class="opt wish-action" data-do="' +
    (job ? 'wish-job' : 'wish') +
    '"' +
    (job ? ids(item.id) : '') +
    '>' +
    icon('list-music') +
    `${ui('加入补歌单')}</button>`
  );
}
function wishCard(w) {
  const ready = (t, confirmed) =>
    '<button class="version" data-do="add"' +
    ids(t.id) +
    '><div><strong>' +
    html(t.title) +
    '</strong><small>' +
    html(ui(t.kind)) +
    ' · ' +
    (confirmed ? ui('本地可唱') : ui('语种待核对')) +
    '</small></div>' +
    icon('plus') +
    '</button>';
  const versions =
    w.ready.map((t) => ready(t, true)).join('') + w.unconfirmed.map((t) => ready(t, false)).join('');
  const found = w.incoming.length > 0;
  const clue = versions ? '' : found ? ui('已找到同名文件，请核对语种和版本') : ui('暂缺 · 等待导入');
  const name = html(w.artist + ' - ' + w.title);
  return (
    '<article class="ticket wish"><div class="row-of-two"><b>' +
    html(w.title) +
    '</b><button class="opt" data-do="unwish"' +
    ids(w.token) +
    `>${ui('移出清单')}</button></div><small>` +
    html(subtxt(w)) +
    '</small>' +
    (clue ? '<em>' + clue + '</em>' : '') +
    versions +
    (found && !versions ? incomingRows(w.incoming) : '') +
    (!found && !versions
      ? `<p>${ui('将授权文件放入 Mac「待导入」文件夹，例如')}</p><div class="wish-file">` +
        name +
        `${ui(' [伴奏].mp3')}</div>`
      : '') +
    '<div class="ticket-buttons"><button data-do="storage">' +
    icon('folder-open') +
    `${ui('导入歌曲')}</button>` +
    (sourceStatus.enabled
      ? '<button data-do="retry-wish"' + ids(w.token) + '>' + icon('search') + `${ui('再点一次')}</button>`
      : '') +
    '</div></article>'
  );
}
let missingSongs = [];
async function wishes() {
  const n = ++pickerSeq;
  showSheet(ui('补歌单'), `<p class="fine">${ui('正在查看本地与待导入歌曲…')}</p>`);
  const result = await api('wishes');
  if (n !== pickerSeq) return;
  missingSongs = result.items;
  const body = missingSongs.length
    ? `<div class="row-of-two"><small>${ui('共 ')}` +
      missingSongs.length +
      `${ui(' 首 · 仅保存在这台 Mac')}</small><button class="opt" data-do="wishes">` +
      icon('refresh-cw') +
      `${ui('重新检查')}</button></div>` +
      `<p class="fine">${ui('按歌手与歌名找本地文件。请核对语种和版本，点唱后可手动移出清单。')}</p>` +
      missingSongs.map(wishCard).join('')
    : empty('list-music', ui('还没有待补的歌'), ui('暂时唱不了的歌可以记在这里。'), '');
  showSheet(ui('补歌单'), body);
}
function incomingRows(songs) {
  return songs
    .map(
      (t) =>
        `<button class="version" data-do="incoming"${ids(t.id)} data-replaces="${html(t.replaces || '')}"><div><strong>${html(t.title)}</strong><small>${html(t.artist)} · ${t.kind === '伴奏' ? ui('伴奏') : ui('本地文件')}</small></div>${sourceAction(t)}</button>`,
    )
    .join('');
}
async function storageSheet() {
  const n = ++pickerSeq;
  const guide = importFolder === 'custom'
    ? ui('把有使用权的文件放到「') + importSetting
    : ui('把有使用权的文件放到「音乐 / ') + (importFolder === 'EchoKTV-RS' ? 'EchoKTV-RS' : 'EchoKTV');
  showSheet(
    ui('导入本地歌曲'),
    `<div class="setup"><div id="incoming"><p>${ui('正在检查待导入目录…')}</p></div>
 <h3>${ui('在 Mac 上准备')}</h3><p>${guide}${ui(' / 待导入」。如果字幕晚到，补放同名 LRC 或 ASS 后再选一次原文件。已有字幕和校准会保留。')}</p>
 <div class="url">${ui('歌手 - 歌名')}${sourceStatus.core ? ui(' [伴奏]') : ''}.mp3<br>${ui('歌手 - 歌名 [伴奏].mp4')}</div>
 <p>${ui('支持 MP3、FLAC、M4A、WAV、MP4、MOV 和 M4V。')}${sourceStatus.core ? ui('当前版本仅导入已有伴奏，文件名需带 [伴奏]。') : ui('原唱用本机模型分离。已有伴奏请加 [伴奏]，可以跳过分离。')}${ui('不会删除源文件。')}</p>
 <button class="pill primary" data-do="storage">${icon('refresh-cw')}${ui('重新检查待导入')}</button><button class="opt full-care" data-do="rescan">${ui('刷新已处理的本地曲库')}</button></div>`,
  );
  const d = await api('inbox');
  if (n !== pickerSeq) return;
  $('incoming').innerHTML = d.items.length
    ? `<p>${ui('选择一首，准备好后会自动加入已点。匹配的失败记录将在成功后移除。')}</p>` +
      incomingRows(d.items)
    : `<p>${ui('待导入文件夹里还没有符合格式的歌曲。')}</p>`;
}
function versionPanel(v) {
  versionFocus = v;
  const note = v.confidence === 'high' ? ui('找到匹配版本') : ui('核对歌手和版本');
  const review = v.page ? xlink(v.page, ui('查看原视频')) : '';
  showSheet(
    note,
    `<b class="work-title">${html(v.title)}</b><p class="fine">${html(v.channel)} · ${html(v.duration)} · ${html(ui(v.kind))}</p>
    <p class="fine">${html(ui(v.reason) || ui('请对照歌手、语种和录音版本。'))}</p>
    ${
      v.flagged || sourceStatus.enabled === false
        ? `<p class="fine">${ui('这版待核对，请选其他版本。')}</p>`
        : `<p class="fine">${ui('仅限平台和权利人允许下载及处理的内容。准备好后自动加入已点。')}</p><button data-do="prepare-authorized" class="pill dark full-care">${ui('已获授权，准备这版')}</button>`
    }
    <div class="actions"><button data-do="redo">${icon('disc-3')}${ui('找其他版本')}</button>
    ${review}<button data-do="storage">${icon('folder-open')}${ui('导入已有歌曲')}</button></div>`,
  );
}

async function careAction(k, b) {
  const id = b.dataset.id,
    t = state?.current;
  if (k === 'wishes') {
    await wishes();
    return true;
  }
  if (k === 'wish-job' || k === 'wish') {
    const item = k === 'wish-job' ? state.jobs.find((j) => j.id === id && j.failed) : originTrack;
    if (!item) {
      message(ui('这条任务已更新'));
      return true;
    }
    b.disabled = true;
    const view = pickerSeq;
    try {
      if (await command('wish', { artist: item.artist, title: item.title, lang: item.lang || '' })) {
        if (view === pickerSeq && k === 'wish') closeSheet();
        message(ui('已记下《') + item.title + ui('》 · 曲库 → 补歌单'));
      }
    } finally {
      b.disabled = false;
    }
    return true;
  }
  if (k === 'unwish') {
    const n = pickerSeq;
    if ((await command('unwish', { token: id })) && n === pickerSeq) await wishes();
    return true;
  }
  if (k === 'retry-wish') {
    const item = missingSongs.find((x) => x.token === id);
    if (item) await singTrack({ ...item, ready: item.ready.map((t) => t.id) });
    return true;
  }
  if (k === 'voice-open') {
    $('voiceCheck').innerHTML =
      `<p class="fine">${ui('选择这版的演唱语言。Mac 将在本地分析人声轨，只保存时间点，应用建议前不会移动歌词。')}</p><div class="ticket-buttons">${[
        ['zh', ui('普通话')],
        ['yue', ui('粤语')],
        ['en', ui('英语')],
      ]
        .map(([code, name]) => `<button data-do="voice-run" data-lang="${code}">${name}</button>`)
        .join('')}</div>`;
    return true;
  }
  if (k === 'voice-run') {
    const ctx = alignment;
    if (!ctx || ctx.key !== t?.key) {
      closeSheet();
      message(ui('已经换歌'));
      return true;
    }
    const controls = document.querySelectorAll('#voiceCheck button');
    controls.forEach((item) => (item.disabled = true));
    try {
      const status = await api('audit', { id: ctx.id, key: ctx.key, language: b.dataset.lang });
      voiceStatus(ctx, status);
    } finally {
      controls.forEach((item) => (item.disabled = false));
    }
    return true;
  }
  if (k === 'calibrate' || k === 'voice-result') {
    await calibrate(t);
    return true;
  }
  if (k === 'feedback') {
    const item = state.current?.id === id ? state.current : getSong(id);
    if (item) feedback(item);
    return true;
  }
  if (k === 'journal') {
    await journal();
    return true;
  }
  if (k === 'resolve') {
    if (await command('resolve', { token: id, value: b.dataset.value === 'true' })) await journal();
    return true;
  }
  if (k === 'replace-song') {
    const item = getSong(id);
    if (item) await versions(item);
    return true;
  }
  if (k === 'choose-issue') {
    reportTarget.category = b.dataset.value;
    document
      .querySelectorAll('[data-do=choose-issue]')
      .forEach((node) => node.setAttribute('aria-pressed', String(node === b)));
    document.querySelector('[data-do=file-issue]').disabled = false;
    return true;
  }
  if (k === 'file-issue') {
    const target = reportTarget;
    b.disabled = true;
    try {
      if (await command('report', { ...target, note: $('issueNote').value.trim() })) {
        closeSheet();
        message(ui('已记录 · 可在曲库的「修复记录」查看'));
      }
    } finally {
      b.disabled = false;
    }
    return true;
  }
  if (k === 'restart-pair') {
    alignment.pair = [];
    driftPanel();
    return true;
  }
  if (k === 'save-drift' || k === 'clear-drift') {
    await saveEdit(b, k === 'save-drift' ? 'drift' : 'clearDrift');
    return true;
  }
  if (k === 'align' && alignment?.mode === 'drift') {
    await takeCue(b);
    return true;
  }
  if (k === 'line-mode' || k === 'track-mode' || k === 'drift-mode') {
    const line = k === 'line-mode';
    alignment.pair = [];
    alignment.mode = k === 'drift-mode' ? 'drift' : line ? 'line' : 'anchor';
    $('cueTools').hidden = k !== 'drift-mode';
    document.querySelector('.phrase-list').hidden = false;
    for (const row of document.querySelectorAll('.phrase-list button')) {
      row.disabled = false;
      row.classList.remove('measured');
    }
    for (const button of document.querySelectorAll('.line-kind button'))
      button.setAttribute('aria-pressed', String(button === b));
    if (k === 'drift-mode') {
      driftPanel();
      return true;
    }
    $('alignHint').textContent = line
      ? ui('听到第一个字时点那一句。只调整这一句的起点，最多 1.25 秒。偏差较大时请先整首对齐。')
      : ui('听到一句的第一个字时点那一行。整首歌词将一起移动。也可以暂停在第一个字再点。');
    return true;
  }
  if (k === 'align' || k === 'suggested' || k === 'clear-lines') {
    await saveEdit(b, k === 'suggested' ? 'auto' : k === 'clear-lines' ? 'clearLines' : alignment.mode);
    return true;
  }
  if (k === 'unfix') {
    if ((state.repairToken || '') !== b.dataset.fix) {
      closeSheet();
      message(ui('校准已更新，请重新打开'));
      return true;
    }
    if (
      t?.key === id &&
      (await command('undo', { id: t.id, key: id, base: state.offset, expected: b.dataset.fix }))
    ) {
      closeSheet();
      message(ui('已撤销上次校准'));
    }
    return true;
  }
  if (k === 'english') {
    go('mix/3');
    return true;
  }
  if (k === 'open-song' || k === 'incoming') {
    if (state.jobs.some((j) => j.id === id && !j.failed)) return true;
    b.disabled = true;
    try {
      await prepare(id, false, '', k === 'incoming' ? 'inbox' : 'open', b.dataset.replaces || '');
    } finally {
      b.disabled = false;
    }
    return true;
  }
  if (k === 'prepare-authorized') {
    if (versionFocus && !b.disabled) {
      b.disabled = true;
      try {
        await prepare(
          versionFocus.id,
          false,
          versionFocus.choice,
          '',
          originTrack?.failed ? originTrack.id : '',
        );
      } finally {
        b.disabled = false;
      }
    }
    return true;
  }
  if (k === 'add-marked') {
    await add(id, true);
    return true;
  }
  if (k === 'storage') {
    await storageSheet();
    return true;
  }
  return false;
}

async function replaceFailure(id, failed) {
  if (await command('replaceFailure', { id, failed })) {
    closeSheet();
    message(ui('已换成本地版本，失败记录已移除'));
  }
}
