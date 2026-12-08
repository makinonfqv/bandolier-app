// Bandolier HIFI Player — interfaz (Linux / Windows).
// HTML/JS sin dependencias; el audio y la biblioteca viven en Rust (Tauri).

const TAURI = window.__TAURI__;
const invoke = (cmd, args) => TAURI.core.invoke(cmd, args);
const listen = (ev, cb) => TAURI.event.listen(ev, cb);

const $ = (sel, root = document) => root.querySelector(sel);
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const collator = new Intl.Collator('es', { sensitivity: 'base', numeric: true });

const EQ_FREQS = ['31', '62', '125', '250', '500', '1K', '2K', '4K', '8K', '16K'];
const EQ_PRESETS = [
  ['Plano', [0, 0, 0, 0, 0, 0, 0, 0, 0, 0]],
  ['Graves', [5, 4, 3, 1, 0, 0, 0, 0, 0, 0]],
  ['Agudos', [0, 0, 0, 0, 0, 0, 1, 2, 3, 4]],
  ['Vocal', [-2, -1, 0, 1, 3, 3, 2, 1, 0, -1]],
  ['Clásica', [3, 2, 1, 0, 0, 0, 0, 1, 2, 3]],
  ['Rock', [4, 3, 1, -1, -2, -1, 1, 2, 3, 3]],
  ['Electrónica', [5, 4, 1, 0, -1, 1, 0, 1, 3, 4]],
];
const SORTS = [
  ['titleAZ', 'Título (A–Z)'],
  ['titleZA', 'Título (Z–A)'],
  ['artist', 'Artista'],
  ['mostTracks', 'Más pistas'],
  ['yearOldest', 'Año'],
  ['yearNewest', 'Año (más reciente)'],
];
const RG_LABELS = { off: 'Desactivado', track: 'Por pista', album: 'Por álbum' };
const TABS = [['albums', 'Álbumes'], ['artists', 'Artistas'], ['songs', 'Canciones'], ['folders', 'Carpetas'], ['playlists', 'Listas']];

const S = {
  platform: 'linux',
  lib: { folders: [], tracks: [] },
  byId: new Map(),
  albums: [], artists: [], folders: [],
  albumByKey: new Map(), artistByKey: new Map(), folderByKey: new Map(),
  settings: null,
  status: null,
  devices: [],
  queue: { ids: [], current: null, version: -1 },
  nav: 'library',
  tab: 'albums',
  route: null,          // {type:'album'|'artist'|'folder', key}
  search: '',
  searchOpen: false,
  sort: 'titleAZ',
  nowPlaying: false,
  queueOpen: false,
  seeking: false,
  scan: null,
};

// ------------------------------------------------------------------ formato

function coverUrl(key) {
  if (!key) return null;
  return S.platform === 'windows' ? `http://cover.localhost/${key}` : `cover://localhost/${key}`;
}
function khz(rate, unit = true) {
  const v = rate / 1000;
  const s = Number.isInteger(v) ? String(v) : v.toFixed(1).replace('.', ',');
  return unit ? `${s} kHz` : s;
}
function shortFormat(t) {
  if (!t) return '';
  if (t.codec === 'DSD') return `DSD${Math.round(t.sampleRate / 44100)}`;
  if (t.lossless) return `${t.bitDepth || 16}/${khz(t.sampleRate, false)}`;
  return t.bitrate ? `${t.bitrate} kbps` : khz(t.sampleRate);
}
function fmtLabel(t) { return !t ? '' : t.codec === 'DSD' ? shortFormat(t) : `${t.codec} ${shortFormat(t)}`; }
function fmtTime(sec) {
  sec = Math.max(0, Math.floor(sec || 0));
  const h = Math.floor(sec / 3600), m = Math.floor((sec % 3600) / 60), s = sec % 60;
  return h ? `${h}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}` : `${m}:${String(s).padStart(2, '0')}`;
}
function letterOf(s) {
  const c = (s || '').normalize('NFD').replace(/[̀-ͯ]/g, '').trim().charAt(0).toUpperCase();
  return c >= 'A' && c <= 'Z' ? c : '#';
}
function artHtml(key, cls = '') {
  const url = coverUrl(key);
  return url
    ? `<img src="${url}" loading="lazy" decoding="async" class="${cls}" onerror="this.replaceWith(Object.assign(document.createElement('div'),{className:'ph',innerHTML:icon('note')}))">`
    : `<div class="ph">${icon('note')}</div>`;
}
function deviceLabel() {
  const st = S.status;
  if (st && st.output) return st.output.deviceName;
  const id = S.settings?.device;
  const d = S.devices.find((x) => x.id === id);
  if (d) return d.name.split(' · ')[0];
  return 'Predeterminado';
}
function signalLine() {
  const st = S.status;
  const dev = deviceLabel().toUpperCase();
  if (!st || !st.track || st.state === 'stopped' || !st.output) return { text: `${dev} • EN ESPERA`, cls: '' };
  const t = st.track, o = st.output;
  let dac = khz(o.rate);
  if (o.bits) dac += ` / ${o.bits} bit`;
  let line = `${fmtLabel(t)} → ${dev} • ${dac}`;
  const sig = st.signal;
  if (t.codec === 'DSD' && !sig.reasons.includes('DSD→PCM')) line += ' • DoP';
  if (sig.state === 'bitperfect') line += ' • BIT-PERFECT';
  else if (sig.reasons.length) line += ' · ' + sig.reasons.join('+');
  return { text: line, cls: sig.state };
}

// ------------------------------------------------------------------ biblioteca

function indexLibrary() {
  S.byId = new Map(S.lib.tracks.map((t) => [t.id, t]));
  const albums = new Map(), artists = new Map(), folders = new Map();
  for (const t of S.lib.tracks) {
    const ak = `${t.albumArtist.toLowerCase()}\u0001${t.album.toLowerCase()}`;
    if (!albums.has(ak)) albums.set(ak, { key: ak, title: t.album, artist: t.albumArtist, year: null, cover: null, tracks: [] });
    const a = albums.get(ak);
    a.tracks.push(t);
    if (!a.cover && t.cover) a.cover = t.cover;
    if (t.year && (!a.year || t.year < a.year)) a.year = t.year;

    const rk = t.albumArtist.toLowerCase();
    if (!artists.has(rk)) artists.set(rk, { key: rk, title: t.albumArtist, cover: null, tracks: [], albums: new Set() });
    const r = artists.get(rk);
    r.tracks.push(t);
    r.albums.add(ak);
    if (!r.cover && t.cover) r.cover = t.cover;

    if (!folders.has(t.folder)) {
      const name = t.folder.split(/[\\/]/).filter(Boolean).pop() || t.folder;
      folders.set(t.folder, { key: t.folder, title: name, cover: null, tracks: [] });
    }
    const f = folders.get(t.folder);
    f.tracks.push(t);
    if (!f.cover && t.cover) f.cover = t.cover;
  }
  const trackOrder = (x, y) => (x.discNumber || 1) - (y.discNumber || 1) || (x.trackNumber || 0) - (y.trackNumber || 0) || collator.compare(x.title, y.title);
  for (const a of albums.values()) a.tracks.sort(trackOrder);
  for (const f of folders.values()) f.tracks.sort(trackOrder);
  S.albums = [...albums.values()];
  S.artists = [...artists.values()];
  S.folders = [...folders.values()];
  S.albumByKey = albums; S.artistByKey = artists; S.folderByKey = folders;
}

function sortGroups(list) {
  const by = (f) => (a, b) => f(a, b);
  const title = (a, b) => collator.compare(a.title, b.title);
  const year = (newest) => (a, b) => {
    if (a.year && b.year && a.year !== b.year) return newest ? b.year - a.year : a.year - b.year;
    if (!a.year && b.year) return 1;
    if (a.year && !b.year) return -1;
    return title(a, b);
  };
  switch (S.sort) {
    case 'titleZA': return list.sort((a, b) => -title(a, b));
    case 'artist': return list.sort(by((a, b) => collator.compare(a.artist || '', b.artist || '') || title(a, b)));
    case 'mostTracks': return list.sort((a, b) => b.tracks.length - a.tracks.length || title(a, b));
    case 'yearOldest': return list.sort(year(false));
    case 'yearNewest': return list.sort(year(true));
    default: return list.sort(title);
  }
}
function sortTracks(list) {
  const title = (a, b) => collator.compare(a.title, b.title);
  switch (S.sort) {
    case 'titleZA': return list.sort((a, b) => -title(a, b));
    case 'artist': return list.sort((a, b) => collator.compare(a.artist, b.artist) || collator.compare(a.album, b.album) || (a.trackNumber || 0) - (b.trackNumber || 0));
    case 'yearOldest': case 'yearNewest': {
      const n = S.sort === 'yearNewest';
      return list.sort((a, b) => (a.year && b.year && a.year !== b.year) ? (n ? b.year - a.year : a.year - b.year) : (!a.year && b.year ? 1 : a.year && !b.year ? -1 : title(a, b)));
    }
    default: return list.sort(title);
  }
}
function matches(q, ...fields) {
  if (!q) return true;
  q = q.toLowerCase();
  return fields.some((f) => (f || '').toLowerCase().includes(q));
}

// ------------------------------------------------------------------ vistas

function render() {
  const main = $('#main');
  let html = '';
  if (S.nav === 'library') html = S.route ? renderDetail() : renderLibrary();
  else if (S.nav === 'sound') html = renderSound();
  else if (S.nav === 'network') html = renderNetwork();
  else html = renderSettings();
  main.innerHTML = html + (S.nowPlaying ? renderNowPlaying() : '') + (S.queueOpen ? renderQueue() : '');
  renderNav();
  renderMini();
  if (S.nav === 'sound') bindEq();
  if (S.searchOpen) { const i = $('#search-input'); if (i && document.activeElement !== i) { i.focus(); i.setSelectionRange(i.value.length, i.value.length); } }
}

function renderNav() {
  const items = [['library', 'library', 'BIBLIOTECA'], ['sound', 'sliders', 'SONIDO'], ['network', 'antenna', 'RED'], ['settings', 'gear', 'AJUSTES']];
  $('#nav').innerHTML = items.map(([k, ic, label]) =>
    `<button data-act="nav" data-v="${k}" class="${S.nav === k && !S.nowPlaying ? 'active' : ''} ${k === 'network' ? 'dim' : ''}">${icon(ic)}${label}</button>`).join('');
}

function header() {
  return `<div class="header">
    <div class="wordmark"><img src="logo.png" alt=""><span class="name">bandolier</span><span class="tag">HIFI PLAYER</span></div>
    <div class="actions">
      ${S.searchOpen ? `<div class="search">${icon('search')}<input id="search-input" placeholder="Buscar" value="${esc(S.search)}" spellcheck="false"><button data-act="search-close">${icon('x')}</button></div>`
        : `<button class="icon-btn" data-act="search-open" title="Buscar">${icon('search')}</button>`}
      <button class="icon-btn" data-act="queue" title="Cola">${icon('list')}</button>
      <button class="icon-btn" data-act="sort-menu" title="Ordenar">${icon('sort')}</button>
      <button class="icon-btn" data-act="lib-menu" title="Más">${icon('more')}</button>
    </div>
  </div>`;
}

function renderLibrary() {
  const tabs = `<div class="tabs">${TABS.map(([k, l]) => `<button class="tab ${S.tab === k ? 'active' : ''} ${k === 'playlists' ? 'disabled' : ''}" data-act="tab" data-v="${k}">${l}</button>`).join('')}</div>`;
  let body;
  if (!S.lib.tracks.length) {
    body = `<div class="empty-lib"><img src="logo.png" alt=""><h2>Tu biblioteca está vacía</h2>
      <div>${S.scan ? 'Leyendo tus carpetas…' : 'Agrega una carpeta con tu música para empezar.'}</div>
      ${S.scan ? '' : `<button class="btn fill small" data-act="add-folder">${icon('plus')} Agregar carpeta</button>`}</div>`;
  } else if (S.tab === 'songs') {
    const list = sortTracks(S.lib.tracks.filter((t) => matches(S.search, t.title, t.artist, t.album)));
    body = `<div class="grid-wrap"><div class="scroll" id="scroller">${songsTable(list, { art: true })}</div>${azIndex(list.map((t) => t.title))}</div>`;
  } else {
    let groups, cls = '', sub;
    if (S.tab === 'artists') {
      groups = S.artists.filter((a) => matches(S.search, a.title)).sort((a, b) => S.sort === 'titleZA' ? -collator.compare(a.title, b.title) : S.sort === 'mostTracks' ? b.tracks.length - a.tracks.length : collator.compare(a.title, b.title));
      cls = 'round';
      sub = (a) => `${a.albums.size} ${a.albums.size === 1 ? 'álbum' : 'álbumes'}`;
    } else if (S.tab === 'folders') {
      groups = sortGroups(S.folders.filter((f) => matches(S.search, f.title, f.key)));
      sub = (f) => `${f.tracks.length} pistas`;
    } else if (S.tab === 'playlists') {
      groups = [];
    } else {
      groups = sortGroups(S.albums.filter((a) => matches(S.search, a.title, a.artist)));
      sub = (a) => esc(a.artist) + (S.sort.startsWith('year') && a.year ? ` · ${a.year}` : '');
    }
    const type = S.tab === 'artists' ? 'artist' : S.tab === 'folders' ? 'folder' : 'album';
    body = groups.length
      ? `<div class="grid-wrap"><div class="scroll" id="scroller"><div class="grid">${groups.map((g, i) => `
        <div class="cell ${cls}" data-act="open" data-type="${type}" data-i="${i}" data-letter="${letterOf(g.title)}">
          <div class="art">${artHtml(g.cover)}${type === 'folder' ? `<div class="folder-badge">${icon('folderFill')}</div>` : ''}
            ${type !== 'artist' ? `<div class="play-badge" data-act="play-group" data-type="${type}" data-i="${i}">${icon('play')}</div>` : ''}</div>
          <div class="t1 ellipsis">${esc(g.title)}</div><div class="t2 ellipsis">${sub(g)}</div>
        </div>`).join('')}</div></div>${azIndex(groups.map((g) => g.title))}</div>`
      : `<div class="empty-lib"><div>${S.tab === 'playlists' ? 'Listas de reproducción: próximamente.' : 'Sin resultados.'}</div></div>`;
    S.visibleGroups = groups;
  }
  return `<section class="page">${header()}${tabs}${body}</section>`;
}

function azIndex(titles) {
  const has = new Set(titles.map(letterOf));
  return `<div class="az">${'#ABCDEFGHIJKLMNOPQRSTUVWXYZ'.split('').map((l) => `<button class="${has.has(l) ? 'has' : ''}" data-act="az" data-v="${l}">${l}</button>`).join('')}</div>`;
}

function songsTable(list, opts = {}) {
  S.visibleTracks = list;
  const cur = S.status?.track?.id;
  return `<table class="tracks"><thead><tr>
      <th class="num">#</th><th>Título</th>${opts.art || opts.artist ? '<th>Artista</th>' : ''}<th class="fmt">Formato</th><th class="dur">Duración</th><th></th></tr></thead><tbody>
    ${list.map((t, i) => `<tr class="row ${t.id === cur ? 'playing' : ''}" data-act="play-track" data-i="${i}" data-letter="${letterOf(t.title)}">
      <td class="num">${opts.art ? `<div class="mini-art">${artHtml(t.cover)}</div>` : (t.trackNumber || i + 1)}</td>
      <td class="title"><div class="ellipsis">${esc(t.title)}</div></td>
      ${opts.art || opts.artist ? `<td class="sub"><div class="ellipsis">${esc(t.artist)}${opts.art ? ` · ${esc(t.album)}` : ''}</div></td>` : ''}
      <td class="fmt tech" style="color:#bdbdbd">${esc(fmtLabel(t))}</td>
      <td class="dur">${fmtTime(t.duration)}</td>
      <td class="more"><button class="icon-btn" data-act="track-menu" data-i="${i}">${icon('more')}</button></td></tr>`).join('')}
    </tbody></table>`;
}

function currentGroup() {
  const r = S.route;
  if (!r) return null;
  return r.type === 'album' ? S.albumByKey.get(r.key) : r.type === 'artist' ? S.artistByKey.get(r.key) : S.folderByKey.get(r.key);
}

function renderDetail() {
  const r = S.route, g = currentGroup();
  if (!g) { S.route = null; return renderLibrary(); }
  const label = r.type === 'album' ? 'Álbum' : r.type === 'artist' ? 'Artista' : 'Carpeta';
  const total = g.tracks.reduce((s, t) => s + t.duration, 0);
  const formats = [...new Set(g.tracks.map(fmtLabel))];
  const techLine = formats.length === 1 ? formats[0] : formats.length ? `${[...new Set(g.tracks.map((t) => t.codec))].join(' · ')}` : '';
  let headInfo;
  if (r.type === 'album') {
    headInfo = `<h1>${esc(g.title)}</h1><div class="artist" data-act="goto-artist" data-v="${esc(g.artist.toLowerCase())}">${esc(g.artist)}</div>
      <div class="meta">${[g.year, `${g.tracks.length} pistas`, fmtTime(total)].filter(Boolean).join(' • ')}</div><div class="tech">${esc(techLine)}</div>`;
  } else if (r.type === 'artist') {
    headInfo = `<h1>${esc(g.title)}</h1><div class="meta">${g.albums.size} ${g.albums.size === 1 ? 'álbum' : 'álbumes'} • ${g.tracks.length} pistas • ${fmtTime(total)}</div>`;
  } else {
    headInfo = `<h1>${esc(g.title)}</h1><div class="meta ellipsis" style="font-size:15px">${esc(g.key)}</div><div class="meta">${g.tracks.length} pistas • ${fmtTime(total)}</div><div class="tech">${esc(techLine)}</div>`;
  }
  let body;
  if (r.type === 'artist') {
    const albums = sortGroups([...g.albums].map((k) => S.albumByKey.get(k)).filter(Boolean));
    S.visibleGroups = albums;
    body = `<div class="grid">${albums.map((a, i) => `<div class="cell" data-act="open" data-type="album" data-i="${i}">
      <div class="art">${artHtml(a.cover)}<div class="play-badge" data-act="play-group" data-type="album" data-i="${i}">${icon('play')}</div></div>
      <div class="t1 ellipsis">${esc(a.title)}</div><div class="t2 ellipsis">${a.year || ''}</div></div>`).join('')}</div>`;
  } else {
    body = songsTable(g.tracks, { artist: r.type === 'folder' });
  }
  return `<section class="page"><div class="scroll">
    <h2 class="page-title"><button class="back icon-btn" data-act="back">${icon('chevronLeft')}</button>${label}
      <span style="flex:1"></span><button class="icon-btn" data-act="group-menu">${icon('more')}</button></h2>
    <div class="detail-head"><div class="cover ${r.type === 'artist' ? 'round' : ''}">${artHtml(g.cover)}</div>
      <div class="info">${headInfo}
        <div class="buttons"><button class="btn fill" data-act="play-all">${icon('play')} Reproducir todo</button>
        <button class="btn outline" data-act="shuffle-all">${icon('shuffle')} Aleatorio</button></div></div></div>
    <div class="detail-body">${body}</div></div></section>`;
}

function renderMini() {
  const st = S.status, t = st?.track;
  const playing = st?.state === 'playing';
  const sig = signalLine();
  $('#mini').innerHTML = S.nowPlaying ? '' : `<div class="mini">
    <div class="art" data-act="open-np">${artHtml(t?.cover)}</div>
    <div class="text" data-act="open-np">
      <div class="t1 ellipsis">${t ? esc(t.title) : 'Nada en reproducción'}</div>
      <div class="t2 ellipsis">${t ? `${esc(t.artist)} — ${esc(t.album)}` : 'Elige un álbum para empezar'}</div>
      ${t ? `<div class="tech sig ellipsis" style="color:${sig.cls === 'bitperfect' ? 'var(--accent)' : sig.cls === 'processed' || sig.cls === 'resampled' ? 'var(--warning)' : 'var(--text-2)'}">${esc(sig.text)}</div>` : ''}
    </div>
    <div class="controls">
      <button data-act="prev" title="Anterior">${icon('prev')}</button>
      <button data-act="toggle" title="Reproducir/Pausa" id="mini-play">${icon(playing ? 'pause' : 'play')}</button>
      <button data-act="next" title="Siguiente">${icon('next')}</button>
      <button class="q" data-act="queue" title="Cola">${icon('list')}</button>
    </div></div>`;
}

function renderNowPlaying() {
  const st = S.status, t = st?.track;
  const playing = st?.state === 'playing';
  const dur = st?.duration || 0, pos = st?.position || 0;
  const sig = signalLine();
  const rep = st?.repeat || 'off';
  return `<section class="np">
    <div class="header">
      <div class="wordmark"><button class="icon-btn" data-act="close-np" style="font-size:24px">${icon('chevronDown')}</button><span class="name">bandolier</span><span class="tag">HIFI PLAYER</span></div>
      <div class="actions"><button class="icon-btn" data-act="volume-pop" title="Volumen">${icon('speaker')}</button>
        <button class="icon-btn" data-act="queue" title="Cola">${icon('list')}</button></div>
    </div>
    ${S.volumeOpen ? volumePop() : ''}
    <div class="np-body">
      <div class="np-art">${artHtml(t?.cover)}</div>
      <div class="np-info">
        <div class="title ellipsis" id="np-title">${t ? esc(t.title) : 'Nada en reproducción'}</div>
        <div class="sub ellipsis">${t ? `${esc(t.artist)} — ${esc(t.album)}` : 'Elige un álbum para empezar'}</div>
        ${t ? `<div class="tech fmt">${esc(fmtLabel(t))}</div>` : ''}
        <input type="range" class="seek" id="seek" min="0" max="${Math.max(dur, 0.001)}" step="0.1" value="${pos}" style="--p:${dur ? (pos / dur) * 100 : 0}%">
        <div class="times" style="width:100%"><span id="np-pos">${fmtTime(pos)}</span><span id="np-dur">${fmtTime(dur)}</span></div>
        <div class="np-controls">
          <button class="side ${st?.shuffle ? 'on' : ''}" data-act="shuffle" title="Aleatorio">${icon('shuffle')}</button>
          <button data-act="prev">${icon('prev')}</button>
          <button class="playbig" data-act="toggle" id="np-play">${icon(playing ? 'pause' : 'play')}</button>
          <button data-act="next">${icon('next')}</button>
          <button class="side ${rep !== 'off' ? 'on' : ''}" data-act="repeat" title="Repetir">${icon(rep === 'one' ? 'repeatOne' : 'repeat')}</button>
        </div>
        <div class="signal ${sig.cls}" id="np-signal">${esc(sig.text)}</div>
      </div>
    </div></section>`;
}

function volumePop() {
  const s = S.settings;
  const v = Math.round((s.bitPerfect ? 1 : s.volume) * 100);
  return `<div class="volume-pop"><div style="display:flex;justify-content:space-between;margin-bottom:8px"><span>Volumen</span><span class="muted" id="vol-val">${v} %</span></div>
    <input type="range" class="white" id="vol" min="0" max="100" value="${v}" ${s.bitPerfect ? 'disabled' : ''} style="--p:${v}%">
    <div class="muted" style="font-size:13px;margin-top:8px">${s.bitPerfect ? 'Fijo en 100 % en modo bit-perfect.' : 'Por debajo de 100 % la señal se procesa digitalmente.'}</div></div>`;
}

function renderQueue() {
  const q = S.queue;
  return `<aside class="queue"><div class="qhead"><h2>Cola</h2><div style="display:flex;gap:6px">
      <button class="btn small outline" data-act="queue-clear">Vaciar</button><button class="icon-btn" data-act="queue">${icon('x')}</button></div></div>
    <div class="scroll" id="queue-list">${q.ids.length ? q.ids.map((id, i) => {
      const t = S.byId.get(id);
      if (!t) return '';
      return `<div class="qrow ${i === q.current ? 'cur' : ''}" data-act="queue-jump" data-i="${i}">
        <div class="qa">${artHtml(t.cover)}</div><div class="tx"><div class="t1 ellipsis">${esc(t.title)}</div><div class="t2 ellipsis">${esc(t.artist)}</div></div>
        <span class="tech" style="color:#888">${fmtTime(t.duration)}</span><button class="x icon-btn" data-act="queue-remove" data-i="${i}">${icon('x')}</button></div>`;
    }).join('') : '<div class="empty">La cola está vacía.</div>'}</div></aside>`;
}

function row({ ico, title, sub, right = '', act = '', cls = '' }) {
  return `<div class="card-row ${act ? 'click' : ''} ${cls}" ${act}><div class="ico">${icon(ico)}</div>
    <div class="body"><div class="rt">${title}</div>${sub ? `<div class="rs">${sub}</div>` : ''}</div>${right}</div>`;
}
function toggle(on, act, locked = false) {
  return `<button class="toggle ${on ? 'on' : ''} ${locked ? 'locked' : ''}" data-act="${act}" ${locked ? 'disabled' : ''}></button>`;
}
function chevronVal(v) { return `<div class="val">${v}${icon('chevronRight')}</div>`; }

function outputSubtitle() {
  const o = S.status?.output;
  const excl = S.platform === 'windows' ? 'WASAPI exclusivo' : S.platform === 'linux' ? 'ALSA directo (hw)' : 'Core Audio';
  if (o) return `Actual: ${khz(o.rate)}${o.bits ? ` / ${o.bits} bit` : ''} · ${o.exclusive ? excl : 'compartido'}`;
  return 'Se abre al reproducir';
}

function renderSound() {
  const s = S.settings, sig = signalLine();
  const bp = s.bitPerfect;
  return `<section class="page"><div class="scroll"><h2 class="page-title">Sonido</h2><div class="cols">
    <div>
      <div class="section-label">Ruta de señal</div>
      <div class="card">
        ${row({ ico: 'route', title: 'Ahora', sub: `<span class="tech sigline" id="sound-signal" style="color:${sig.cls === 'bitperfect' ? 'var(--accent)' : sig.cls === 'processed' || sig.cls === 'resampled' ? 'var(--warning)' : '#ddd'}">${esc(sig.text)}</span>` })}
        ${row({ ico: 'device', title: 'Salida', right: chevronVal(esc(deviceLabel())), act: 'data-act="pick-device"' })}
        ${row({ ico: 'seal', title: 'Modo bit-perfect', sub: 'Desactiva EQ, ReplayGain y volumen digital, y abre el DAC en exclusiva a la frecuencia y profundidad de cada pista.', right: toggle(bp, 'set-bitperfect') })}
      </div>
      <div class="section-label">Volumen</div>
      <div class="card">
        ${row({ ico: 'speaker', title: 'Volumen', sub: bp ? 'Fijo en 100 % en modo bit-perfect.' : 'Por debajo de 100 % la señal se procesa digitalmente.',
          right: `<div style="display:flex;align-items:center;gap:16px;width:320px"><input type="range" class="white" id="vol2" min="0" max="100" value="${Math.round((bp ? 1 : s.volume) * 100)}" ${bp ? 'disabled' : ''} style="--p:${Math.round((bp ? 1 : s.volume) * 100)}%"><span class="muted" id="vol2-val" style="width:60px;text-align:right;white-space:nowrap">${Math.round((bp ? 1 : s.volume) * 100)} %</span></div>` })}
        ${row({ ico: 'gauge', title: 'ReplayGain', sub: 'Normaliza el volumen con las etiquetas de cada archivo.', right: chevronVal(bp ? 'Desactivado (bit-perfect)' : RG_LABELS[s.replayGain]), act: bp ? '' : 'data-act="pick-rg"' })}
      </div>
    </div>
    <div>
      <div class="section-label">Ecualizador</div>
      <div class="card">
        ${row({ ico: 'sliders', title: 'Ecualizador', sub: bp ? 'No disponible en modo bit-perfect.' : '10 bandas. Con el ecualizador activo la señal deja de ser bit-perfect.', right: toggle(s.eqEnabled && !bp, 'set-eq', bp) })}
        ${row({ ico: 'list', title: 'Preajustes', right: chevronVal(esc(s.eqPreset || 'Personalizado')), act: 'data-act="pick-preset"' })}
        <div class="eq ${s.eqEnabled && !bp ? '' : 'off'}" id="eq">
          ${eqBand('pre', s.preamp, 'PRE')}
          ${s.eqGains.map((g, i) => eqBand(i, g, EQ_FREQS[i])).join('')}
        </div>
        ${row({ ico: 'undo', title: 'Restablecer', sub: 'Pone todas las bandas y el preamplificador en 0 dB.', act: 'data-act="eq-reset"' })}
      </div>
    </div></div></div></section>`;
}

function eqBand(id, val, label) {
  return `<div class="band ${id === 'pre' ? 'pre' : ''}"><div class="db" id="db-${id}">${val >= 0 ? '+' : ''}${Math.round(val)}</div>
    <div class="vtrack" data-band="${id}"><div class="fillbar"></div><div class="knob"></div></div><div class="hz">${label}</div></div>`;
}

function bindEq() {
  const H = 300, KN = 24;
  const place = (el, v) => {
    const y = (1 - (v + 12) / 24) * (H - KN);
    el.querySelector('.knob').style.top = `${y}px`;
    const fill = el.querySelector('.fillbar');
    const mid = (H - KN) / 2 + KN / 2, cy = y + KN / 2;
    fill.style.top = `${Math.min(mid, cy)}px`;
    fill.style.height = `${Math.abs(mid - cy)}px`;
  };
  document.querySelectorAll('.vtrack').forEach((el) => {
    const id = el.dataset.band;
    const get = () => (id === 'pre' ? S.settings.preamp : S.settings.eqGains[+id]);
    place(el, get());
    el.addEventListener('pointerdown', (e) => {
      if (S.settings.bitPerfect) return;
      el.setPointerCapture(e.pointerId);
      const move = (ev) => {
        const r = el.getBoundingClientRect();
        let v = 12 - ((ev.clientY - r.top - KN / 2) / (H - KN)) * 24;
        v = Math.round(Math.max(-12, Math.min(12, v)));
        if (id === 'pre') S.settings.preamp = v; else S.settings.eqGains[+id] = v;
        place(el, v);
        $(`#db-${id}`).textContent = `${v >= 0 ? '+' : ''}${v}`;
        S.settings.eqPreset = 'Personalizado';
        saveEqSoon();
      };
      move(e);
      el.onpointermove = move;
      el.onpointerup = () => { el.onpointermove = null; render(); };
    });
  });
}
let eqTimer = null;
function saveEqSoon() {
  clearTimeout(eqTimer);
  eqTimer = setTimeout(() => {
    const s = S.settings;
    const patch = { eqGains: s.eqGains, preamp: s.preamp, eqPreset: s.eqPreset };
    if (!s.eqEnabled) patch.eqEnabled = true;
    updateSettings(patch, false);
  }, 120);
}

function renderNetwork() {
  return `<section class="page"><div class="scroll"><h2 class="page-title">Red</h2><div class="soon">
    <div class="big">${icon('antenna')}</div><h2>Próximamente</h2>
    <p>Música desde tu red local y streaming: carpetas compartidas (SMB), servidores DLNA/UPnP y radios por Internet.</p></div></div></section>`;
}

function renderSettings() {
  const s = S.settings, bp = s.bitPerfect;
  const exclName = S.platform === 'windows' ? 'WASAPI exclusivo: el DAC queda solo para Bandolier; los demás sonidos van por otra salida.'
    : S.platform === 'linux' ? 'ALSA directo (hw:): sin PulseAudio/PipeWire de por medio. Elige tu DAC en «Dispositivo de salida».'
    : 'El DAC queda solo para Bandolier.';
  const folders = S.lib.folders.length;
  return `<section class="page"><div class="scroll"><h2 class="page-title">Ajustes</h2><div class="cols">
    <div>
      <div class="section-label">Salida</div>
      <div class="card">
        ${row({ ico: 'device', title: 'Dispositivo de salida', sub: outputSubtitle(), right: chevronVal(esc(deviceLabel())), act: 'data-act="pick-device"' })}
        ${row({ ico: 'seal', title: 'Modo bit-perfect', sub: 'Desactiva EQ, ReplayGain y volumen digital, y ajusta el DAC a la frecuencia y profundidad de cada pista.', right: toggle(bp, 'set-bitperfect') })}
        ${row({ ico: 'wave', title: 'Salida directa', sub: 'Reproduce a la frecuencia de cada pista cuando el DAC la soporta.', right: toggle(s.directOutput || bp, 'set-direct', bp) })}
        ${row({ ico: 'lock', title: 'Modo exclusivo', sub: exclName, right: toggle(s.exclusive || bp, 'set-exclusive', bp) })}
        ${row({ ico: 'gauge', title: 'ReplayGain', sub: 'Normaliza el volumen con las etiquetas de cada archivo.', right: chevronVal(bp ? 'Desactivado' : RG_LABELS[s.replayGain]), act: bp ? '' : 'data-act="pick-rg"' })}
        ${row({ ico: 'wave', title: 'DSD nativo (DoP)', sub: 'Envía DSF/DFF sin convertir a DACs compatibles. Requiere modo exclusivo, sin EQ y volumen al 100 %; si no, se convierte a PCM de alta resolución.', right: toggle(s.dsdDop, 'set-dsd') })}
      </div>
    </div>
    <div>
      <div class="section-label">Biblioteca</div>
      <div class="card">
        ${row({ ico: 'folder', title: 'Carpetas de música', sub: `${folders} ${folders === 1 ? 'carpeta' : 'carpetas'} · ${S.lib.tracks.length} pistas`, right: `<div class="val">${icon('chevronRight')}</div>`, act: 'data-act="folders-sheet"' })}
        ${row({ ico: 'refresh', title: 'Reescanear', sub: S.scan ? `Leyendo… ${S.scan.done} de ${S.scan.total}` : 'Vuelve a leer las carpetas para encontrar cambios.', act: 'data-act="rescan"' })}
      </div>
      <div class="section-label">Acerca de</div>
      <div class="card">
        ${row({ ico: 'info', title: 'Bandolier HIFI Player', sub: `Versión 1.1 · ${S.platform === 'windows' ? 'Windows' : S.platform === 'linux' ? 'Linux' : S.platform}`, right: '<img src="logo.png" alt="" style="width:38px;height:38px">' })}
        ${row({ ico: 'doc', title: 'Formatos soportados', sub: 'FLAC, ALAC, WAV, AIFF, APE, WavPack, MP3, AAC, OGG Vorbis, Opus y DSD (DSF/DFF), más hojas CUE · hasta 32 bit / 384 kHz y DSD256 según el DAC.' })}
      </div>
    </div></div></div></section>`;
}

// ------------------------------------------------------------------ menús y hojas

function closeOverlay() { $('#overlay').innerHTML = ''; }

function showMenu(anchor, items) {
  const r = anchor.getBoundingClientRect();
  $('#overlay').innerHTML = `<div class="sheet-back" style="background:transparent" data-act="overlay-close"></div>
    <div class="menu" style="top:${Math.min(r.bottom + 6, innerHeight - 40 * items.length - 20)}px;left:${Math.max(10, Math.min(r.right - 240, innerWidth - 250))}px">
    ${items.map((it, i) => it === '-' ? '<div class="sep"></div>' : `<button data-menu="${i}" class="${it.sel ? 'sel' : ''}">${it.icon ? icon(it.icon) : ''}${esc(it.label)}</button>`).join('')}</div>`;
  $('#overlay').querySelectorAll('[data-menu]').forEach((b) => b.addEventListener('click', (e) => {
    e.stopPropagation();
    const it = items[+b.dataset.menu];
    closeOverlay();
    it.run();
  }));
}

function showSheet(title, options, footer = '') {
  $('#overlay').innerHTML = `<div class="sheet-back" data-act="overlay-close"><div class="sheet" onclick="event.stopPropagation()">
    <h3>${esc(title)}</h3><div class="opts">${options.map((o, i) => `<div class="opt" data-opt="${i}">${o.icon ? icon(o.icon) : ''}<div style="min-width:0"><div class="ellipsis">${esc(o.label)}</div>${o.sub ? `<div class="sub">${esc(o.sub)}</div>` : ''}</div>
      ${o.sel ? `<span class="chk">${icon('seal')}</span>` : ''}${o.remove ? `<button class="icon-btn" data-remove="${i}" style="margin-left:auto">${icon('trash')}</button>` : ''}</div>`).join('')}</div>${footer}</div></div>`;
  $('#overlay').querySelectorAll('[data-opt]').forEach((el) => el.addEventListener('click', (e) => {
    const o = options[+el.dataset.opt];
    if (e.target.closest('[data-remove]')) { o.remove(); return; }
    if (o.run) { closeOverlay(); o.run(); }
  }));
}

async function pickDevice() {
  S.devices = await invoke('list_devices');
  const cur = S.settings.device || 'default';
  showSheet('Dispositivo de salida', S.devices.map((d) => ({
    label: d.name.split(' · ')[0], sub: d.name.includes(' · ') ? d.name.split(' · ').slice(1).join(' · ') : (d.exclusiveCapable && S.platform === 'linux' ? d.id : ''),
    icon: 'device', sel: d.id === cur, run: () => updateSettings({ device: d.id === 'default' ? null : d.id }),
  })));
}
function pickRg() {
  showSheet('ReplayGain', Object.entries(RG_LABELS).map(([k, l]) => ({ label: l, sel: S.settings.replayGain === k, run: () => updateSettings({ replayGain: k }) })));
}
function pickPreset() {
  showSheet('Preajustes', EQ_PRESETS.map(([name, gains]) => ({
    label: name, sel: S.settings.eqPreset === name,
    run: () => updateSettings({ eqPreset: name, eqGains: gains, eqEnabled: name !== 'Plano' || S.settings.eqEnabled }),
  })));
}
function foldersSheet() {
  showSheet('Carpetas de música', S.lib.folders.map((f) => ({
    label: f.split(/[\\/]/).filter(Boolean).pop() || f, sub: f, icon: 'folder',
    remove: async () => { await invoke('remove_folder', { path: f }); S.lib.folders = S.lib.folders.filter((x) => x !== f); foldersSheet(); },
  })), `<div class="foot"><button class="btn small outline" data-act="overlay-close">Listo</button><button class="btn small fill" data-act="add-folder">${icon('plus')} Agregar carpeta</button></div>`);
}

function trackMenu(anchor, list, i) {
  const t = list[i];
  showMenu(anchor, [
    { label: 'Reproducir', icon: 'play', run: () => invoke('play', { ids: list.map((x) => x.id), index: i }) },
    { label: 'Reproducir a continuación', icon: 'playNext', run: () => invoke('enqueue', { ids: [t.id], next: true }) },
    { label: 'Agregar a la cola', icon: 'queueAdd', run: () => invoke('enqueue', { ids: [t.id], next: false }) },
    '-',
    { label: 'Ir al álbum', icon: 'album', run: () => go({ type: 'album', key: `${t.albumArtist.toLowerCase()}\u0001${t.album.toLowerCase()}` }) },
    { label: 'Ir al artista', icon: 'person', run: () => go({ type: 'artist', key: t.albumArtist.toLowerCase() }) },
    { label: 'Ir a la carpeta', icon: 'folder', run: () => go({ type: 'folder', key: t.folder }) },
  ]);
}

function go(route) {
  S.nav = 'library'; S.route = route; S.nowPlaying = false; render();
  $('.scroll')?.scrollTo(0, 0);
}

// ------------------------------------------------------------------ acciones

async function updateSettings(patch, rerender = true) {
  S.settings = await invoke('update_settings', { patch });
  if (rerender) render();
}

function groupFromEl(el) {
  const list = S.visibleGroups || [];
  return list[+el.dataset.i];
}

const actions = {
  nav: (el) => { S.nav = el.dataset.v; S.nowPlaying = false; S.volumeOpen = false; if (S.nav === 'library' && S.lastNav === 'library') S.route = null; S.lastNav = S.nav; render(); },
  tab: (el) => { if (el.dataset.v === 'playlists') return; S.tab = el.dataset.v; S.route = null; saveUi(); render(); },
  'search-open': () => { S.searchOpen = true; render(); },
  'search-close': () => { S.searchOpen = false; S.search = ''; render(); },
  'sort-menu': (el) => showMenu(el, SORTS.map(([k, l]) => ({ label: l, sel: S.sort === k, run: () => { S.sort = k; saveUi(); render(); } }))),
  'lib-menu': (el) => showMenu(el, [
    { label: 'Agregar carpeta…', icon: 'plus', run: addFolder },
    { label: 'Carpetas de música', icon: 'folder', run: foldersSheet },
    { label: 'Reescanear', icon: 'refresh', run: rescan },
  ]),
  'add-folder': () => { closeOverlay(); addFolder(); },
  'folders-sheet': foldersSheet,
  rescan,
  open: (el) => { const g = groupFromEl(el); if (g) go({ type: el.dataset.type, key: g.key }); },
  'play-group': (el) => { const g = groupFromEl(el); if (g) invoke('play', { ids: g.tracks.map((t) => t.id), index: 0 }); },
  'play-track': (el) => { const list = S.visibleTracks || []; invoke('play', { ids: list.map((t) => t.id), index: +el.dataset.i }); },
  'track-menu': (el) => trackMenu(el, S.visibleTracks || [], +el.dataset.i),
  'group-menu': (el) => {
    const g = currentGroup(); if (!g) return;
    const ids = g.tracks.map((t) => t.id);
    showMenu(el, [
      { label: 'Reproducir a continuación', icon: 'playNext', run: () => invoke('enqueue', { ids, next: true }) },
      { label: 'Agregar a la cola', icon: 'queueAdd', run: () => invoke('enqueue', { ids, next: false }) },
    ]);
  },
  back: () => { S.route = S.prevRoute || null; S.prevRoute = null; render(); },
  'goto-artist': (el) => { S.prevRoute = S.route; S.route = { type: 'artist', key: el.dataset.v }; render(); },
  'play-all': () => { const g = currentGroup(); if (g) invoke('play', { ids: g.tracks.map((t) => t.id), index: 0 }); },
  'shuffle-all': () => { const g = currentGroup(); if (g) invoke('play_shuffled', { ids: g.tracks.map((t) => t.id) }); },
  az: (el) => {
    const target = document.querySelector(`#scroller [data-letter="${el.dataset.v}"]`);
    if (target) target.scrollIntoView({ block: 'start' });
  },
  'open-np': () => { S.nowPlaying = true; render(); },
  'close-np': () => { S.nowPlaying = false; S.volumeOpen = false; render(); },
  'volume-pop': () => { S.volumeOpen = !S.volumeOpen; render(); },
  toggle: () => invoke('toggle_pause').then(refreshStatus),
  prev: () => invoke('prev').then(refreshStatus),
  next: () => invoke('next').then(refreshStatus),
  shuffle: () => invoke('set_shuffle', { on: !S.status?.shuffle }).then(refreshStatus),
  repeat: () => {
    const nextMode = { off: 'all', all: 'one', one: 'off' }[S.status?.repeat || 'off'];
    invoke('set_repeat', { mode: nextMode }).then(refreshStatus);
  },
  queue: async () => { S.queueOpen = !S.queueOpen; if (S.queueOpen) await refreshQueue(); render(); },
  'queue-jump': (el) => invoke('queue_jump', { index: +el.dataset.i }),
  'queue-remove': (el, e) => { e.stopPropagation(); invoke('queue_remove', { index: +el.dataset.i }); },
  'queue-clear': () => invoke('queue_clear'),
  'pick-device': pickDevice,
  'pick-rg': pickRg,
  'pick-preset': pickPreset,
  'set-bitperfect': () => updateSettings({ bitPerfect: !S.settings.bitPerfect }),
  'set-direct': () => updateSettings({ directOutput: !S.settings.directOutput }),
  'set-dsd': () => updateSettings({ dsdDop: !S.settings.dsdDop }),
  'set-exclusive': () => updateSettings({ exclusive: !S.settings.exclusive }),
  'set-eq': () => updateSettings({ eqEnabled: !S.settings.eqEnabled }),
  'eq-reset': () => updateSettings({ eqGains: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0], preamp: 0, eqPreset: 'Plano' }),
  'overlay-close': closeOverlay,
};

document.addEventListener('click', (e) => {
  const el = e.target.closest('[data-act]');
  if (!el) return;
  const fn = actions[el.dataset.act];
  if (!fn) return;
  if (el.dataset.act === 'play-group' || el.dataset.act === 'track-menu') e.stopPropagation();
  fn(el, e);
});

document.addEventListener('input', (e) => {
  const t = e.target;
  if (t.id === 'search-input') {
    S.search = t.value;
    clearTimeout(S.searchTimer);
    S.searchTimer = setTimeout(() => { const pos = t.selectionStart; render(); const i = $('#search-input'); if (i) i.setSelectionRange(pos, pos); }, 150);
  } else if (t.id === 'seek') {
    S.seeking = true;
    t.style.setProperty('--p', `${(t.value / t.max) * 100}%`);
    $('#np-pos').textContent = fmtTime(+t.value);
  } else if (t.id === 'vol' || t.id === 'vol2') {
    t.style.setProperty('--p', `${t.value}%`);
    const lbl = $(t.id === 'vol' ? '#vol-val' : '#vol2-val');
    if (lbl) lbl.textContent = `${t.value} %`;
    clearTimeout(S.volTimer);
    S.volTimer = setTimeout(() => updateSettings({ volume: +t.value / 100 }, false), 60);
  }
});
document.addEventListener('change', (e) => {
  if (e.target.id === 'seek') {
    invoke('seek', { seconds: +e.target.value }).then(() => setTimeout(() => { S.seeking = false; }, 300));
  }
});

document.addEventListener('keydown', (e) => {
  if (e.target.tagName === 'INPUT' && e.target.type !== 'range') {
    if (e.key === 'Escape') actions['search-close']();
    return;
  }
  const mod = e.ctrlKey || e.metaKey;
  if (e.key === ' ') { e.preventDefault(); actions.toggle(); }
  else if (mod && e.key === 'ArrowRight') { e.preventDefault(); actions.next(); }
  else if (mod && e.key === 'ArrowLeft') { e.preventDefault(); actions.prev(); }
  else if (e.key === 'ArrowRight' && S.status?.track) invoke('seek', { seconds: S.status.position + 10 });
  else if (e.key === 'ArrowLeft' && S.status?.track) invoke('seek', { seconds: Math.max(0, S.status.position - 10) });
  else if (mod && e.key.toLowerCase() === 'f') { e.preventDefault(); S.nav = 'library'; S.nowPlaying = false; S.searchOpen = true; render(); }
  else if (e.key === 'Escape') { if ($('#overlay').innerHTML) closeOverlay(); else if (S.queueOpen) actions.queue(); else if (S.nowPlaying) actions['close-np'](); }
});

async function addFolder() {
  const p = await invoke('add_folder');
  if (p && !S.lib.folders.includes(p)) S.lib.folders.push(p);
  render();
}
async function rescan() { await invoke('rescan'); S.scan = { done: 0, total: 0 }; render(); }

function saveUi() { invoke('update_settings', { patch: { ui: { tab: S.tab, sort: S.sort } } }).then((s) => { S.settings = s; }); }

// ------------------------------------------------------------------ estado en vivo

let lastKey = '';
function refreshStatus() {
  return invoke('status').then((st) => {
    S.status = st;
    const key = `${st.state}|${st.track?.id}|${st.shuffle}|${st.repeat}|${st.output?.rate}|${st.output?.bits}|${st.signal.state}|${st.signal.reasons.join()}|${st.error}`;
    if (key !== lastKey) {
      const prevTrack = lastKey.split('|')[1];
      lastKey = key;
      if (st.error) toast(st.error, 5000);
      if (S.nowPlaying || S.nav === 'sound' || S.nav === 'settings' || prevTrack !== String(st.track?.id)) {
        // No re-renderizar mientras se arrastra un control.
        if (!document.querySelector('.vtrack[style], :active')) render(); else renderMini();
      } else renderMini();
      document.querySelectorAll('.tracks tr.row').forEach((r) => {
        const t = (S.visibleTracks || [])[+r.dataset.i];
        r.classList.toggle('playing', !!t && t.id === st.track?.id);
      });
    }
    if (S.nowPlaying && !S.seeking) {
      const sk = $('#seek');
      if (sk) {
        sk.max = Math.max(st.duration, 0.001); sk.value = st.position;
        sk.style.setProperty('--p', `${st.duration ? (st.position / st.duration) * 100 : 0}%`);
        $('#np-pos').textContent = fmtTime(st.position);
        $('#np-dur').textContent = fmtTime(st.duration);
      }
    }
    if (S.queueOpen && st.queueVersion !== S.queue.version) refreshQueue().then(render);
    else if (S.queueOpen && st.index !== S.queue.current) { S.queue.current = st.index; render(); }
  }).catch(() => {});
}
async function refreshQueue() { S.queue = await invoke('get_queue'); }

let toastTimer;
function toast(msg, ms = 2500) {
  let el = $('#toast');
  if (!el) { el = document.createElement('div'); el.id = 'toast'; el.className = 'toast'; document.body.appendChild(el); }
  el.innerHTML = msg;
  clearTimeout(toastTimer);
  if (ms) toastTimer = setTimeout(() => el.remove(), ms);
}

async function loadLibrary() {
  S.lib = await invoke('get_library');
  indexLibrary();
}

async function init() {
  S.platform = await invoke('platform');
  document.body.dataset.platform = S.platform;
  S.settings = await invoke('get_settings');
  const ui = S.settings.ui || {};
  if (ui.tab) S.tab = ui.tab;
  if (ui.sort) S.sort = ui.sort;
  await loadLibrary();
  invoke('list_devices').then((d) => { S.devices = d; });
  if (await invoke('is_scanning')) S.scan = { done: 0, total: 0 };
  render();
  await listen('scan-progress', (ev) => {
    S.scan = ev.payload;
    toast(`Leyendo biblioteca <span class="tech">${ev.payload.done} / ${ev.payload.total}</span>`, 0);
    if (S.nav === 'settings') render();
  });
  await listen('library-updated', async () => {
    S.scan = null;
    $('#toast')?.remove();
    await loadLibrary();
    render();
  });
  refreshStatus();
  setInterval(refreshStatus, 300);
}

init();
